package io.github.docfaizal.fenrirstorage

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.os.CancellationSignal
import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import java.util.Locale

internal const val SEARCH_RESULT_LIMIT = 200
private const val INDEX_VERSION = 2

internal data class IndexQuery(val term: String) {
    val prefix = term.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_") + "%"
    val allowsContains = term.codePointCount(0, term.length) >= 3
}

internal fun indexQuery(text: String) = IndexQuery(text.trim().lowercase(Locale.ROOT))

internal data class IndexSnapshot(val builtAt: Long, val possiblyStale: Boolean)
internal data class IndexMatches(val entries: List<StorageEntry>, val truncated: Boolean)

internal class StorageIndex(private val context: Context, private val root: Path) {
    private val database = context.getDatabasePath("name-index.db")
    private val preferences by lazy { context.getSharedPreferences("name-index", Context.MODE_PRIVATE) }

    fun snapshot(): IndexSnapshot? = if (database.isFile) {
        IndexSnapshot(preferences.getLong("built-at", 0), preferences.getBoolean("possibly-stale", false))
    } else null

    fun markChanged() {
        if (database.isFile) preferences.edit().putBoolean("possibly-stale", true).apply()
    }

    fun rebuild(): Pair<Int, Int> {
        val stats = context.openOrCreateDatabase(database.name, Context.MODE_PRIVATE, null).use { db ->
            db.beginTransaction()
            try {
                db.execSQL("DROP TABLE IF EXISTS files")
                db.execSQL("CREATE TABLE files (path TEXT PRIMARY KEY, name TEXT COLLATE NOCASE NOT NULL, " +
                    "path_key TEXT COLLATE NOCASE NOT NULL, dir INTEGER NOT NULL)")
                var count = 0
                var skipped = 0
                db.compileStatement("INSERT INTO files (path, name, path_key, dir) VALUES (?, ?, ?, ?)").use { insert ->
                    fun add(path: Path, directory: Boolean) {
                        checkCancelled()
                        val relative = root.relativize(path).toString()
                        insert.bindString(1, relative)
                        insert.bindString(2, path.fileName.toString().lowercase(Locale.ROOT))
                        insert.bindString(3, relative.lowercase(Locale.ROOT))
                        insert.bindLong(4, if (directory) 1 else 0)
                        insert.executeInsert()
                        count++
                    }
                    Files.walkFileTree(root, object : SimpleFileVisitor<Path>() {
                        override fun preVisitDirectory(dir: Path, attrs: BasicFileAttributes): FileVisitResult {
                            checkCancelled()
                            if (dir != root) {
                                if (dir.fileName.toString().startsWith(".fenrir-")) return FileVisitResult.SKIP_SUBTREE
                                add(dir, true)
                            }
                            return FileVisitResult.CONTINUE
                        }

                        override fun visitFile(file: Path, attrs: BasicFileAttributes): FileVisitResult {
                            checkCancelled()
                            if (attrs.isRegularFile) add(file, false)
                            return FileVisitResult.CONTINUE
                        }

                        override fun visitFileFailed(file: Path, error: IOException): FileVisitResult {
                            if (file == root) throw error
                            checkCancelled()
                            skipped++
                            return FileVisitResult.CONTINUE
                        }
                    })
                }
                checkCancelled()
                db.execSQL("CREATE INDEX files_name ON files(name)")
                db.execSQL("CREATE INDEX files_path_key ON files(path_key)")
                checkCancelled()
                db.version = INDEX_VERSION
                db.setTransactionSuccessful()
                count to skipped
            } finally {
                db.endTransaction()
            }
        }
        preferences.edit().putLong("built-at", System.currentTimeMillis()).putBoolean("possibly-stale", false).apply()
        return stats
    }

    fun find(text: String, cancellation: CancellationSignal): IndexMatches {
        val query = indexQuery(text)
        if (query.term.isEmpty()) return IndexMatches(emptyList(), false)
        check(database.isFile) { "Build the local index first." }
        return SQLiteDatabase.openDatabase(database.path, null, SQLiteDatabase.OPEN_READONLY).use { db ->
            val current = db.version >= INDEX_VERSION
            if (!current) {
                db.rawQuery("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'files'", null,
                    cancellation).use { check(it.moveToFirst()) { "Build the local index first." } }
            }
            val matches = ArrayList<StorageEntry>()
            val limit = SEARCH_RESULT_LIMIT + 1
            val pathKey = if (current) "path_key" else "path COLLATE NOCASE"
            val literalPath = if (current) "path_key" else "lower(path)"

            fun add(where: String, order: String, vararg args: String) {
                val remaining = limit - matches.size
                if (remaining <= 0) return
                db.rawQuery("SELECT path, dir FROM files WHERE $where $order LIMIT $remaining", args,
                    cancellation).use { cursor ->
                    while (cursor.moveToNext()) {
                        cancellation.throwIfCanceled()
                        matches.add(StorageEntry(root.resolve(cursor.getString(0)), cursor.getInt(1) != 0))
                    }
                }
            }
            add("name LIKE ? ESCAPE '\\'", "ORDER BY name", query.prefix)
            add("$pathKey LIKE ? ESCAPE '\\' AND name NOT LIKE ? ESCAPE '\\'", "ORDER BY $pathKey",
                query.prefix, query.prefix)
            if (query.allowsContains) {
                add("(instr(name, ?) > 0 OR instr($literalPath, ?) > 0) " +
                    "AND name NOT LIKE ? ESCAPE '\\' AND $pathKey NOT LIKE ? ESCAPE '\\'", "",
                    query.term, query.term, query.prefix, query.prefix)
            }
            IndexMatches(matches.take(SEARCH_RESULT_LIMIT), matches.size > SEARCH_RESULT_LIMIT)
        }
    }
}
