package io.github.docfaizal.fenrirstorage

import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.nio.file.Path
import java.util.concurrent.TimeUnit

internal class RootReader(private val cache: File, private val root: Path) {
    private val base = "/data/media/0"

    fun check() {
        require(root.toString() == "/storage/emulated/0") { "Root browsing supports primary user 0." }
        require(output("id -u") { it.bufferedReader().readText().trim() } == "0") { "Root is unavailable." }
    }

    fun list(current: Path): List<StorageEntry> {
        val remote = remotePath(current)
        val command = """
            ${guard(remote)} &&
            find ${quote(remote)} -mindepth 1 -maxdepth 1 -exec sh -c '
                for item do
                    if [ -L "${"$"}item" ]; then continue
                    elif [ -d "${"$"}item" ]; then kind=d
                    elif [ -f "${"$"}item" ]; then kind=f
                    else continue
                    fi
                    printf "%s\000%s\000" "${"$"}kind" "${"$"}item"
                done
            ' sh {} +
        """.trimIndent()
        return output(command) { input ->
            val stream = input.buffered()
            val entries = ArrayList<StorageEntry>()
            while (true) {
                checkCancelled()
                val kind = token(stream) ?: break
                val name = requireNotNull(token(stream))
                require(kind == "d" || kind == "f") { "Unexpected root listing." }
                require(name.startsWith("$base/")) { "Unexpected root path." }
                val local = root.resolve(name.removePrefix("$base/")).normalize()
                require(local.parent == current) { "Unexpected root path." }
                entries += StorageEntry(local, kind == "d")
                require(entries.size <= 50_000) { "This directory exceeds the browser entry limit." }
            }
            sortedEntries(entries)
        }
    }

    fun details(path: Path): String {
        val remote = remotePath(path)
        return output("${guard(remote)} && stat -c 'Mode %a | uid %u | gid %g | size %s | modified %y' " +
                "-- ${quote(remote)} && ls -Zd -- ${quote(remote)}") {
            it.bufferedReader().readText()
        }
    }

    private fun remotePath(path: Path): String {
        require(path.normalize() == path && path.startsWith(root))
        return if (path == root) base else "$base/${root.relativize(path)}"
    }

    private fun guard(path: String) = generateSequence(path) { value ->
        value.substringBeforeLast('/').takeIf { it.length >= base.length }
    }.joinToString(" && ") { "! test -L ${quote(it)}" }

    private fun <T> output(command: String, read: (InputStream) -> T): T {
        val file = File.createTempFile("fenrir-root-", ".tmp", cache)
        try {
            val process = ProcessBuilder("su", "-c", command).redirectErrorStream(true).redirectOutput(file).start()
            try {
                process.outputStream.close()
                require(process.waitFor(20, TimeUnit.SECONDS)) { "Root request timed out." }
                require(process.exitValue() == 0) { "Root could not read this path." }
                require(file.length() <= 32L * 1024 * 1024) { "Root listing exceeds the browser limit." }
                return file.inputStream().use(read)
            } finally {
                if (process.isAlive) process.destroyForcibly()
            }
        } finally {
            file.delete()
        }
    }

    private fun token(stream: InputStream): String? {
        val value = ByteArrayOutputStream()
        while (true) {
            when (val next = stream.read()) {
                -1 -> {
                    require(value.size() == 0) { "Incomplete root listing." }
                    return null
                }
                0 -> return value.toString(Charsets.UTF_8.name())
                else -> value.write(next)
            }
            require(value.size() <= 16_384) { "Overlong root path." }
        }
    }

    private fun quote(value: String) = "'" + value.replace("'", "'\"'\"'") + "'"
}
