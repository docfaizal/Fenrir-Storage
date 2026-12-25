package io.github.docfaizal.fenrirstorage

import java.io.InputStream
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.attribute.FileTime
import java.security.MessageDigest
import java.time.Instant
import org.json.JSONObject

internal data class ManifestFile(val name: String, val bytes: Long, val hash: String, val modified: Instant)
internal data class RestoreManifest(val files: List<ManifestFile>, val sourceVerified: Boolean)
internal data class TimestampChange(val path: Path, val source: ManifestFile, val current: FileTime)
internal data class ManifestCheck(
    val matching: Int,
    val differences: List<String>,
    val timestamps: List<TimestampChange>,
    val total: Int,
) {
    fun summary() = "Verified bytes $matching/$total · timestamp differences ${timestamps.size} · missing, inaccessible or corrupt ${differences.size}"
}

internal fun parseRestoreManifest(input: InputStream): RestoreManifest {
    val byteLimit = 32 * 1024 * 1024
    val bytes = input.readNBytes(byteLimit + 1)
    require(bytes.size <= byteLimit) { "This manifest exceeds the 32 MiB import limit." }
    val json = JSONObject(bytes.decodeToString(throwOnInvalidSequence = true))
    require(json.getInt("version") == 1 && json.getString("status") == "complete" &&
        json.getBoolean("destination_verified")) { "Choose a completed, verified Fenrir v1 manifest." }
    val entries = json.getJSONArray("entries")
    require(entries.length() <= 100_000) { "This manifest has too many entries." }
    val names = HashSet<String>()
    val files = buildList {
        for (i in 0 until entries.length()) {
            checkCancelled()
            val item = entries.getJSONObject(i)
            val name = item.getString("path")
            require(validManifestName(name) && names.add(name)) { "An unsafe or duplicate path was found in the manifest." }
            when (item.getString("kind")) {
                "directory" -> continue
                "file" -> Unit
                else -> error("This manifest contains an unsupported item type.")
            }
            val hash = item.getString("sha256").lowercase(java.util.Locale.ROOT)
            require(hash.length == 64 && hash.all { it in 'a'..'f' || it in '0'..'9' }) { "An entry has an invalid SHA-256 checksum." }
            val length = item.getLong("bytes")
            val fraction = item.getLong("modified_nanoseconds")
            require(length >= 0 && fraction in 0..999_999_999L) { "An entry's size or timestamp is invalid." }
            add(ManifestFile(name, length, hash, Instant.ofEpochSecond(item.getLong("modified_seconds"), fraction)))
        }
    }
    return RestoreManifest(files, json.optBoolean("source_verified"))
}

internal fun validManifestName(name: String) = name.isNotEmpty() && name.split('/').all {
    it.isNotEmpty() && it != "." && it != ".." && '\u0000' !in it
}

internal fun checkManifest(files: StorageFiles, destination: Path, manifest: RestoreManifest): ManifestCheck {
    val buffer = ByteArray(256 * 1024)
    val missing = ArrayList<String>()
    val timestamps = ArrayList<TimestampChange>()
    var matching = 0
    for (entry in manifest.files) {
        checkCancelled()
        try {
            val target = files.checked(destination.resolve(entry.name))
            require(!restricted(files.root, target)) { "Protected app storage" }
            require(matchesFile(target, entry, buffer)) { "Size or hash differs" }
            matching++
            val current = Files.getLastModifiedTime(target, NOFOLLOW_LINKS)
            if (current.toInstant() != entry.modified) timestamps += TimestampChange(target, entry, current)
        } catch (cancelled: InterruptedException) {
            throw cancelled
        } catch (failure: Exception) {
            missing += "${entry.name} · ${failure.message ?: "unavailable"}"
        }
    }
    return ManifestCheck(matching, missing, timestamps, manifest.files.size)
}

internal data class TimeRepair(val updated: Int, val rounded: Int, val failures: List<String>, val media: List<Path>)

internal fun applyTimestamps(files: StorageFiles, changes: List<TimestampChange>): TimeRepair {
    val buffer = ByteArray(256 * 1024)
    var exact = 0
    var rounded = 0
    val failed = ArrayList<String>()
    val media = ArrayList<Path>()
    for (change in changes) {
        checkCancelled()
        try {
            val target = files.checked(change.path)
            require(!restricted(files.root, target) && matchesFile(target, change.source, buffer)) { "Contents changed after preview" }
            require(Files.getLastModifiedTime(target, NOFOLLOW_LINKS) == change.current) { "Timestamp changed after preview" }
            val desired = change.source.modified
            Files.setLastModifiedTime(target, FileTime.from(desired))
            val actual = Files.getLastModifiedTime(target, NOFOLLOW_LINKS).toInstant()
            when {
                actual == desired -> exact++
                actual.epochSecond == desired.epochSecond -> rounded++
                else -> {
                    Files.setLastModifiedTime(target, change.current)
                    error("Android could not retain the original timestamp")
                }
            }
            if (mediaType(target) != null && noMediaMarker(files.root, target.parent) == null) media.add(target)
        } catch (cancelled: InterruptedException) {
            throw cancelled
        } catch (error: Exception) {
            failed += "${change.source.name} · ${error.message ?: "repair failed"}"
        }
    }
    return TimeRepair(exact, rounded, failed, media)
}

private fun matchesFile(path: Path, entry: ManifestFile, buffer: ByteArray): Boolean {
    if (!Files.isRegularFile(path, NOFOLLOW_LINKS) || Files.size(path) != entry.bytes) return false
    val before = Files.getLastModifiedTime(path, NOFOLLOW_LINKS)
    val hash = MessageDigest.getInstance("SHA-256")
    Files.newInputStream(path, NOFOLLOW_LINKS).use { stream ->
        while (true) {
            checkCancelled()
            val count = stream.read(buffer)
            if (count < 0) break
            hash.update(buffer, 0, count)
        }
    }
    return Files.getLastModifiedTime(path, NOFOLLOW_LINKS) == before && Files.size(path) == entry.bytes &&
        java.util.HexFormat.of().formatHex(hash.digest()) == entry.hash
}
