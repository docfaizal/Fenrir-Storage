package io.github.docfaizal.fenrirstorage

import android.content.ContentResolver
import android.media.ExifInterface
import android.provider.MediaStore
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
    val suppressed = generateSequence(if (attrs.isDirectory) path else path.parent) { it.parent }
        .takeWhile { it.startsWith(files.root) }
        .firstOrNull { Files.isRegularFile(it.resolve(".nomedia"), NOFOLLOW_LINKS) }
    return buildString {
        appendLine(path)
        if (attrs.isRegularFile) appendLine("Size  ${attrs.size()} bytes")
        appendLine("File modified  ${attrs.lastModifiedTime()}")
        appendLine("Readable  ${Files.isReadable(path)} · Writable  ${Files.isWritable(path)}")
        if (suppressed != null) appendLine(".nomedia  $suppressed")
        if (attrs.isRegularFile && mediaType(path)?.startsWith("image/") == true) {
            val captured = runCatching {
                ExifInterface(path.toString()).getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL)
            }.getOrNull()
            appendLine("EXIF capture  ${captured ?: "unavailable"}")
        }
        if (attrs.isRegularFile && mediaType(path) != null) append(mediaStoreDetails(resolver, path))
    }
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
