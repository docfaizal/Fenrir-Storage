package io.github.docfaizal.fenrirstorage

import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import java.util.Locale

internal data class StorageEntry(val path: Path, val directory: Boolean) {
    val name: String get() = path.fileName.toString()
}

internal fun checkCancelled() {
    if (Thread.currentThread().isInterrupted) throw InterruptedException()
}

internal class StorageFiles(val root: Path) {
    fun checked(path: Path): Path {
        val normalized = path.normalize()
        require(normalized.startsWith(root)) { "Path is outside shared storage." }
        var current = root
        if (normalized == root) return normalized
        for (part in root.relativize(normalized)) {
            current = current.resolve(part)
            require(!Files.isSymbolicLink(current)) { "Symbolic links are excluded." }
        }
        return normalized
    }

    private fun writable(path: Path): Path {
        val safe = checked(path)
        require(safe != root) { "The storage root cannot be changed." }
        require(listOf("Android/data", "Android/obb").none { safe.startsWith(root.resolve(it)) }) {
            "Android manages this directory."
        }
        return safe
    }

    fun list(path: Path): List<StorageEntry> {
        val entries = ArrayList<StorageEntry>()
        Files.newDirectoryStream(checked(path)).use { stream ->
            for (child in stream) {
                checkCancelled()
                val attrs = try {
                    Files.readAttributes(child, BasicFileAttributes::class.java, NOFOLLOW_LINKS)
                } catch (_: IOException) {
                    continue
                }
                if (attrs.isDirectory || attrs.isRegularFile) entries += StorageEntry(child, attrs.isDirectory)
                require(entries.size <= 50_000) { "This directory exceeds the browser entry limit." }
            }
        }
        return sortedEntries(entries)
    }

    fun rename(entry: StorageEntry, name: String) {
        require(name.isNotBlank() && name !in listOf(".", "..") &&
                '/' !in name && '\u0000' !in name && name.toByteArray().size <= 255) {
            "Enter one valid file name."
        }
        val source = writable(entry.path)
        if (source.fileName.toString() == name) return
        if (entry.directory) inspectTree(source)
        Files.move(source, writable(source.resolveSibling(name)))
    }

    fun transfer(entries: List<StorageEntry>, destination: Path, move: Boolean) {
        val base = checked(destination)
        val mapping = entries.map {
            val source = if (move) writable(it.path) else checked(it.path)
            val target = writable(base.resolve(it.name))
            require(!target.startsWith(source) && !Files.exists(target, NOFOLLOW_LINKS)) {
                "A destination already exists or is inside the source."
            }
            if (move && it.directory) inspectTree(source)
            source to target
        }
        for ((source, target) in mapping) {
            checkCancelled()
            if (move) {
                Files.move(source, target)
            } else {
                val stage = Files.createTempDirectory(base, ".fenrir-copy-")
                try {
                    val payload = stage.resolve("payload")
                    copyTree(source, payload)
                    checkCancelled()
                    Files.move(payload, target)
                } finally {
                    discard(stage)
                }
            }
        }
    }

    fun delete(entries: List<StorageEntry>) {
        for (entry in entries) inspectTree(writable(entry.path))
        for (entry in entries) discard(writable(entry.path), cancellable = true)
    }

    private fun inspectTree(path: Path) {
        Files.walkFileTree(path, object : SimpleFileVisitor<Path>() {
            override fun preVisitDirectory(dir: Path, attrs: BasicFileAttributes): FileVisitResult {
                checkCancelled()
                writable(dir)
                return FileVisitResult.CONTINUE
            }

            override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult {
                checkCancelled()
                require(attrs.isRegularFile) { "The selection contains a link or special file." }
                return FileVisitResult.CONTINUE
            }
        })
    }

    private fun copyTree(source: Path, target: Path) {
        Files.walkFileTree(source, object : SimpleFileVisitor<Path>() {
            override fun preVisitDirectory(dir: Path, attrs: BasicFileAttributes): FileVisitResult {
                checkCancelled()
                Files.createDirectory(target.resolve(source.relativize(dir)))
                return FileVisitResult.CONTINUE
            }

            override fun postVisitDirectory(dir: Path, error: IOException?): FileVisitResult {
                if (error != null) throw error
                Files.setLastModifiedTime(target.resolve(source.relativize(dir)), Files.getLastModifiedTime(dir))
                return FileVisitResult.CONTINUE
            }

            override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult {
                checkCancelled()
                require(attrs.isRegularFile) { "The selection contains a link or special file." }
                val copy = target.resolve(source.relativize(file))
                Files.copy(file, copy, NOFOLLOW_LINKS)
                require(Files.isRegularFile(copy, NOFOLLOW_LINKS)) { "The source changed during copy." }
                Files.setLastModifiedTime(copy, attrs.lastModifiedTime())
                return FileVisitResult.CONTINUE
            }
        })
    }

    private fun discard(path: Path, cancellable: Boolean = false) {
        Files.walkFileTree(path, object : SimpleFileVisitor<Path>() {
            override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult {
                if (cancellable) checkCancelled()
                Files.delete(file)
                return FileVisitResult.CONTINUE
            }

            override fun postVisitDirectory(dir: Path, error: IOException?): FileVisitResult {
                if (error != null) throw error
                if (cancellable) checkCancelled()
                Files.delete(dir)
                return FileVisitResult.CONTINUE
            }
        })
    }
}

internal fun sortedEntries(entries: List<StorageEntry>): List<StorageEntry> =
    entries.sortedWith(compareBy({ !it.directory }, { it.name.lowercase(Locale.ROOT) }, { it.name }))
