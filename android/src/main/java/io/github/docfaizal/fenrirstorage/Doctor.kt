package io.github.docfaizal.fenrirstorage

import android.content.ContentResolver
import android.content.Context
import android.media.MediaScannerConnection
import android.provider.MediaStore
import android.system.Os
import java.io.IOException
import java.nio.file.FileVisitResult.CONTINUE
import java.nio.file.FileVisitResult.SKIP_SUBTREE
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.coroutines.resume

internal data class CleanupCandidate(val path: Path, val reason: String, val canQuarantine: Boolean = false)

internal data class DoctorReport(
    val scope: Path,
    val inspected: Int,
    val missing: List<Path>,
    val stale: List<Path>,
    val staleDates: List<Path>,
    val markers: Set<Path>,
    val blocked: Int,
    val providerUnavailable: Boolean,
    val excluded: Int,
    val cleanup: List<CleanupCandidate>,
) {
    fun summary(root: Path) = buildString {
        appendLine("Folder  ${root.relativize(scope)}")
        appendLine("Inspected files  $inspected")
        appendLine("Missing from visible media index  ${missing.size}")
        appendLine("Visible rows without a file  ${stale.size}")
        appendLine("Indexed modification dates differ  ${staleDates.size}")
        appendLine("Media excluded by .nomedia  $excluded")
        appendLine("Unreadable or restricted items  $blocked")
        append("Cleanup candidates for review  ${cleanup.size}")
        if (providerUnavailable) appendLine("\nSome MediaStore results were unavailable.")
    }
}

private data class IndexRow(val modified: Long?)

internal fun resolveRelative(files: StorageFiles, input: String): Path {
    require(input.isNotBlank() && !input.startsWith('/') && input.split('/').all {
        it.isNotEmpty() && it != "." && it != ".." && '\u0000' !in it
    }) { "Use a relative shared-storage path such as DCIM/Camera." }
    return files.checked(files.root.resolve(input))
}

internal fun restricted(root: Path, path: Path): Boolean {
    if (!path.startsWith(root)) return true
    val parts = root.relativize(path).iterator()
    return parts.hasNext() && parts.next().toString().equals("Android", ignoreCase = true) &&
        parts.hasNext() && parts.next().toString().let { it.equals("data", true) || it.equals("obb", true) }
}

internal fun auditRestore(context: Context, files: StorageFiles, folder: Path): DoctorReport {
    val scope = files.checked(folder)
    require(scope != files.root && Files.isDirectory(scope, NOFOLLOW_LINKS)) { "Choose a specific shared-storage folder." }
    require(!restricted(files.root, scope)) { "Android manages this directory. Use an app-supported restore path." }
    val media = LinkedHashMap<Path, Long>()
    val markers = LinkedHashSet<Path>()
    val cleanup = ArrayList<CleanupCandidate>()
    val populated = HashSet<Path>()
    val markerForFolder = HashMap<Path, Path?>()
    var inspected = 0
    var visited = 0
    var blocked = 0
    var excluded = 0
    fun countVisit() {
        checkCancelled()
        require(++visited <= 50_000) { "This folder exceeds the 50,000-item diagnostic limit. Choose a smaller folder." }
    }
    Files.walkFileTree(scope, object : SimpleFileVisitor<Path>() {
        override fun preVisitDirectory(dir: Path, attrs: BasicFileAttributes): java.nio.file.FileVisitResult {
            countVisit()
            populated.add(dir.parent)
            if (restricted(files.root, dir)) {
                blocked++
                return SKIP_SUBTREE
            }
            val name = dir.fileName.toString()
            if (name.matches(Regex("\\.fenrir-[A-Za-z0-9]{8}"))) {
                cleanup += CleanupCandidate(dir, "Possible interrupted Fenrir restore stage", canQuarantine = true)
                return SKIP_SUBTREE
            }
            if (dir.parent == files.root.resolve("Android/media") && name.contains('.')) {
                val visible = try {
                    @Suppress("DEPRECATION")
                    context.packageManager.getPackageInfo(name, 0)
                    true
                } catch (_: android.content.pm.PackageManager.NameNotFoundException) { false }
                if (!visible) cleanup += CleanupCandidate(dir, "Package is absent or hidden from this app")
            }
            return CONTINUE
        }

        override fun visitFile(path: Path, attrs: BasicFileAttributes): java.nio.file.FileVisitResult {
            countVisit()
            populated.add(path.parent)
            if (!attrs.isRegularFile || !Files.isReadable(path)) {
                blocked++
                return CONTINUE
            }
            inspected++
            val name = path.fileName.toString()
            if (name.endsWith(".partial", ignoreCase = true) || name.endsWith(".tmp", ignoreCase = true)) {
                cleanup += CleanupCandidate(path, "Temporary filename, ${attrs.size()} bytes")
            } else if (attrs.size() >= 64L * 1024 * 1024 && path.any { it.toString() in listOf("cache", ".cache") }) {
                cleanup += CleanupCandidate(path, "Large item under a cache-named folder, ${attrs.size()} bytes")
            }
            if (mediaType(path)?.let { it.startsWith("image/") || it.startsWith("video/") } == true) {
                val marker = if (markerForFolder.containsKey(path.parent)) markerForFolder[path.parent] else {
                    noMediaMarker(files.root, path.parent).also { markerForFolder[path.parent] = it }
                }
                if (marker == null) media[path] = attrs.lastModifiedTime().toInstant().epochSecond else {
                    markers.add(marker)
                    excluded++
                }
            }
            return CONTINUE
        }

        override fun visitFileFailed(file: Path, exc: IOException): java.nio.file.FileVisitResult {
            countVisit()
            populated.add(file.parent)
            blocked++
            return CONTINUE
        }

        override fun postVisitDirectory(dir: Path, exc: IOException?): java.nio.file.FileVisitResult {
            if (exc != null) blocked++
            else if (!populated.remove(dir) && dir != scope) cleanup += CleanupCandidate(dir, "Empty directory")
            return CONTINUE
        }
    })
    val rows = scopedMedia(context.contentResolver, files, scope)
    val missing = if (rows == null) emptyList() else media.keys.filter { it !in rows }
    val stale = rows.orEmpty().keys.filter { path ->
        checkCancelled()
        !restricted(files.root, path) && Files.notExists(path, NOFOLLOW_LINKS)
    }
    val staleDates = media.keys.filter { path ->
        rows?.get(path)?.modified?.let { it != media[path] } == true
    }
    return DoctorReport(scope, inspected, missing, stale, staleDates, markers, blocked, rows == null, excluded, cleanup)
}

private fun scopedMedia(resolver: ContentResolver, files: StorageFiles, scope: Path): Map<Path, IndexRow>? {
    val relative = files.root.relativize(scope).toString() + "/"
    val wildcard = relative.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%"
    val collection = listOf(MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY),
        MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY))
    val folder = MediaStore.MediaColumns.RELATIVE_PATH
    return try {
        val rows = LinkedHashMap<Path, IndexRow>()
        for (uri in collection) {
            resolver.query(uri, arrayOf(folder, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.DATE_MODIFIED),
                "$folder LIKE ? ESCAPE '\\'", arrayOf(wildcard), null)?.use { cursor ->
                while (cursor.moveToNext()) {
                    checkCancelled()
                    require(rows.size <= 50_000) { "Too many visible MediaStore rows. Choose a smaller folder." }
                    val parent = cursor.getString(0) ?: continue
                    val name = cursor.getString(1) ?: continue
                    if (name.isBlank() || '/' in name || name == "." || name == "..") continue
                    val path = runCatching { resolveRelative(files, parent + name) }.getOrNull() ?: continue
                    if (path.startsWith(scope)) rows[path] = IndexRow(if (cursor.isNull(2)) null else cursor.getLong(2))
                }
            } ?: return null
        }
        rows
    } catch (_: SecurityException) { null } catch (_: IllegalArgumentException) { null }
}

internal data class ScanResult(val callbacks: Int, val returnedUri: Int, val indexed: Int, val total: Int) {
    override fun toString() = "Scanner callbacks $callbacks/$total · URIs $returnedUri · visible indexed files $indexed/$total"
}

internal suspend fun scanSelected(context: Context, files: StorageFiles, selected: List<Path>): ScanResult {
    require(selected.size <= 1000) { "Select at most 1,000 files per rescan." }
    val plan = planMediaScan(files, selected.map { StorageEntry(it, false) })
    require(plan.excluded == 0) { "A selected folder is excluded by .nomedia. Review Photo Picker first." }
    var callbacks = 0
    var returned = 0
    for (chunk in plan.paths.chunked(64)) {
        val responses = LinkedHashMap<String, Boolean>()
        withTimeoutOrNull(30_000) {
            suspendCancellableCoroutine { continuation ->
                MediaScannerConnection.scanFile(context, chunk.map(Path::toString).toTypedArray(), null) { path, uri ->
                    synchronized(responses) {
                        if (continuation.isActive) {
                            responses[path] = uri != null
                            if (responses.size == chunk.size) continuation.resume(Unit)
                        }
                    }
                }
            }
        }
        synchronized(responses) {
            callbacks += responses.size
            returned += responses.values.count { it }
        }
    }
    val indexed = visibleMediaRows(context.contentResolver, files.root, plan.paths).values.count { it == true }
    return ScanResult(callbacks, returned, indexed, plan.paths.size)
}

internal fun inspectPermissions(files: StorageFiles, path: Path, rootReader: RootReader?): String {
    val safe = files.checked(path)
    val attrs = Os.lstat(safe.toString())
    val label = runCatching { Os.getxattr(safe.toString(), "security.selinux").decodeToString().trimEnd('\u0000') }.getOrNull()
    val parent = Os.lstat(safe.parent.toString())
    return buildString {
        appendLine("UID ${attrs.st_uid} · GID ${attrs.st_gid} · mode ${(attrs.st_mode and 0xfff).toString(8)}")
        appendLine("Readable ${Files.isReadable(safe)} · Writable ${Files.isWritable(safe)}")
        appendLine("SELinux ${label ?: "unavailable through shared storage"}")
        if (attrs.st_uid != parent.st_uid || attrs.st_gid != parent.st_gid) appendLine("Owner differs from the parent. Android storage policies can account for this.")
        if (!Files.isReadable(safe)) appendLine("This app cannot read the selected path. Check the folder and shared-storage access.")
        rootReader?.let { appendLine("Direct media view"); append(it.details(safe)) }
    }
}

internal data class ReversibleRename(val original: Path, val renamed: Path)

internal fun changeMarker(files: StorageFiles, marker: Path): ReversibleRename = reversibleRename(files, marker,
    marker.resolveSibling(".fenrir-nomedia-disabled"), requireDirectory = false)

internal fun quarantineStage(files: StorageFiles, stage: Path): ReversibleRename {
    require(stage.fileName.toString().matches(Regex("\\.fenrir-[A-Za-z0-9]{8}"))) { "Only a Fenrir staging directory can be quarantined." }
    return reversibleRename(files, stage, stage.resolveSibling("${stage.fileName}.quarantined"), requireDirectory = true)
}

internal fun undoRename(files: StorageFiles, change: ReversibleRename) {
    reversibleRename(files, change.renamed, change.original, requireDirectory = Files.isDirectory(change.renamed, NOFOLLOW_LINKS))
}

private fun reversibleRename(files: StorageFiles, from: Path, to: Path, requireDirectory: Boolean): ReversibleRename {
    val source = files.checked(from)
    val target = files.checked(to)
    require(source.parent == target.parent && !restricted(files.root, source) && !restricted(files.root, target)) { "This path cannot be changed." }
    require(if (requireDirectory) Files.isDirectory(source, NOFOLLOW_LINKS) else Files.isRegularFile(source, NOFOLLOW_LINKS)) { "The previewed item has changed." }
    Files.move(source, target)
    return ReversibleRename(source, target)
}
