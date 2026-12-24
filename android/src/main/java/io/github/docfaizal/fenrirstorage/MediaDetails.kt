package io.github.docfaizal.fenrirstorage

import android.content.ContentResolver
import android.media.ExifInterface
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Bundle
import android.provider.BaseColumns
import android.provider.MediaStore
import android.system.Os
import android.webkit.MimeTypeMap
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.attribute.BasicFileAttributes
import java.time.Instant
import java.util.Locale

internal fun mediaType(path: Path): String? {
    val extension = path.fileName.toString().substringAfterLast('.', "").lowercase(Locale.ROOT)
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
        ?.takeIf { it.startsWith("image/") || it.startsWith("video/") || it.startsWith("audio/") }
}

internal fun mediaDetails(resolver: ContentResolver, files: StorageFiles, entry: StorageEntry): String {
    val path = files.checked(entry.path)
    val attrs = Files.readAttributes(path, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
    val marker = noMediaMarker(files.root, if (attrs.isDirectory) path else path.parent)
    val permissions = Os.lstat(path.toString())
    val type = if (attrs.isRegularFile) mediaType(path) else null
    return buildString {
        appendLine(path)
        if (attrs.isRegularFile) appendLine("Size  ${attrs.size()} bytes")
        appendLine("File modified  ${attrs.lastModifiedTime()}")
        appendLine("Readable  ${Files.isReadable(path)} · Writable  ${Files.isWritable(path)}")
        appendLine("Mode  ${(permissions.st_mode and 0xfff).toString(8)} · uid ${permissions.st_uid} · gid ${permissions.st_gid}")
        if (marker != null) appendLine(".nomedia  $marker")
        if (type?.startsWith("image/") == true) {
            val captured = runCatching {
                ExifInterface(path.toString()).getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL)
            }.getOrNull()
            appendLine("EXIF capture  ${captured ?: "unavailable"}")
        }
        if (type?.startsWith("video/") == true) {
            val date = runCatching {
                MediaMetadataRetriever().use {
                    it.setDataSource(path.toString())
                    it.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DATE)
                }
            }.getOrNull()
            appendLine("Embedded video date  ${date ?: "unavailable"}")
        }
        if (type != null) append(mediaStoreDetails(resolver, path))
    }
}

internal fun noMediaMarker(root: Path, folder: Path): Path? = generateSequence(folder) { it.parent }
    .takeWhile { it.startsWith(root) }
    .map { it.resolve(".nomedia") }
    .firstOrNull { Files.isRegularFile(it, NOFOLLOW_LINKS) }

internal data class MediaAudit(
    val localImagesVisible: Boolean?,
    val localVideosVisible: Boolean?,
    val folderMedia: Int,
    val missing: List<StorageEntry>,
    val excluded: Int,
    val unavailable: Int,
    val marker: Path?,
)

internal data class MediaScanPlan(val paths: List<Path>, val excluded: Int)

internal fun planMediaScan(files: StorageFiles, entries: List<StorageEntry>): MediaScanPlan {
    val paths = entries.map {
        val path = files.checked(it.path)
        require(Files.isRegularFile(path, NOFOLLOW_LINKS)) { "A selected file is unavailable." }
        path
    }.distinct()
    val markers = paths.map { it.parent }.distinct().associateWith { noMediaMarker(files.root, it) }
    val allowed = paths.filter { markers[it.parent] == null }
    return MediaScanPlan(allowed, paths.size - allowed.size)
}

private fun mediaCollection(type: String): Uri = when {
    type.startsWith("image/") -> MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    type.startsWith("video/") -> MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    else -> MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
}

internal fun visibleMediaRows(resolver: ContentResolver, root: Path, paths: List<Path>): Map<Path, Boolean?> {
    val groups = paths.groupBy { path ->
        mediaType(path)?.let { mediaCollection(it) } to path.parent
    }
    return buildMap {
        for ((group, members) in groups) {
            checkCancelled()
            val (uri, folder) = group
            val names: Set<String>? = uri?.let { collection ->
                val relative = if (folder == root) "" else root.relativize(folder).toString() + "/"
                val column = MediaStore.MediaColumns.RELATIVE_PATH
                val (filter, args) = if (relative.isEmpty()) {
                    "($column IS NULL OR $column IN (?, ?))" to arrayOf("", "/")
                } else "$column = ?" to arrayOf(relative)
                val requested = members.mapTo(HashSet()) { it.fileName.toString() }
                try {
                    resolver.query(collection, arrayOf(MediaStore.MediaColumns.DISPLAY_NAME), filter, args, null)
                        ?.use { cursor ->
                            buildSet<String> {
                                while (size < requested.size && cursor.moveToNext()) {
                                    checkCancelled()
                                    val name = cursor.getString(0)
                                    if (name != null && name in requested) add(name)
                                }
                            }
                        }
                } catch (_: SecurityException) {
                    null
                } catch (_: IllegalArgumentException) {
                    null
                }
            }
            for (path in members) put(path, names?.contains(path.fileName.toString()))
        }
    }
}

internal fun auditFolderMedia(resolver: ContentResolver, files: StorageFiles, folder: Path): MediaAudit {
    val images = MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val videos = MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val candidates = files.list(folder).filter { entry ->
        !entry.directory && mediaType(entry.path)?.let { it.startsWith("image/") || it.startsWith("video/") } == true
    }
    val marker = noMediaMarker(files.root, folder)
    val excluded = if (marker != null) candidates.size else 0
    val rows = if (marker != null) emptyMap() else visibleMediaRows(resolver, files.root, candidates.map { it.path })
    val limit = Bundle().apply { putInt(ContentResolver.QUERY_ARG_LIMIT, 1) }
    fun visible(uri: Uri) = runCatching {
        resolver.query(uri, arrayOf(BaseColumns._ID), limit, null)?.use { it.moveToFirst() }
    }.getOrNull()
    return MediaAudit(visible(images), visible(videos), candidates.size,
        candidates.filter { rows[it.path] == false }, excluded, rows.values.count { it == null }, marker)
}

private fun mediaStoreDetails(resolver: ContentResolver, path: Path): String {
    return try {
        resolver.query(
            MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY),
            arrayOf(MediaStore.MediaColumns.DATE_TAKEN, MediaStore.MediaColumns.DATE_MODIFIED,
                MediaStore.MediaColumns.DATE_ADDED),
            "${MediaStore.MediaColumns.DATA} = ?", arrayOf(path.toString()), null
        )?.use { cursor ->
            if (!cursor.moveToFirst()) return@use "MediaStore  no visible row for this path"
            val labels = listOf("capture", "modified", "added")
            labels.indices.joinToString("\n") { index ->
                val value = if (cursor.isNull(index) || cursor.getLong(index) <= 0) "unavailable"
                else if (index == 0) Instant.ofEpochMilli(cursor.getLong(index)).toString()
                else Instant.ofEpochSecond(cursor.getLong(index)).toString()
                "MediaStore ${labels[index]}  $value"
            }
        } ?: "MediaStore  unavailable"
    } catch (_: SecurityException) {
        "MediaStore  permission denied"
    } catch (_: IllegalArgumentException) {
        "MediaStore  dates unavailable on this provider"
    }
}
