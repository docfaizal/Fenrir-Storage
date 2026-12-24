package io.github.docfaizal.fenrirstorage

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import java.io.IOException
import java.nio.file.FileVisitResult
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.SimpleFileVisitor
import java.nio.file.attribute.BasicFileAttributes
import java.util.Locale

internal class StorageIndex(private val context: Context, private val root: Path) {
    private fun open(): SQLiteDatabase = context.openOrCreateDatabase("name-index.db", Context.MODE_PRIVATE, null)

    fun rebuild(): Pair<Int, Int> = open().use { db ->
        db.execSQL("CREATE TABLE IF NOT EXISTS files (path TEXT PRIMARY KEY, name TEXT COLLATE NOCASE, dir INTEGER)")
        db.execSQL("CREATE INDEX IF NOT EXISTS files_name ON files(name)")
        db.beginTransaction()
        try {
            db.delete("files", null, null)
            var count = 0
            var skipped = 0
            db.compileStatement("INSERT INTO files (path, name, dir) VALUES (?, ?, ?)").use { insert ->
                fun add(path: Path, directory: Boolean) {
                    checkCancelled()
                    insert.bindString(1, root.relativize(path).toString())
                    insert.bindString(2, path.fileName.toString().lowercase(Locale.ROOT))
                    insert.bindLong(3, if (directory) 1 else 0)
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
            db.setTransactionSuccessful()
            count to skipped
        } finally {
            db.endTransaction()
        }
    }

    fun find(text: String): List<StorageEntry> {
        require(text.isNotBlank()) { "Enter the start of a file or folder name." }
        require(context.getDatabasePath("name-index.db").isFile) { "Build the local index first." }
        val prefix = text.lowercase(Locale.ROOT).replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")
        return open().use { db ->
            db.rawQuery("SELECT path, dir FROM files WHERE name LIKE ? ESCAPE '\\' ORDER BY name LIMIT 200",
                arrayOf("$prefix%")).use { cursor ->
                buildList {
                    while (cursor.moveToNext()) {
                        checkCancelled()
                        add(StorageEntry(root.resolve(cursor.getString(0)), cursor.getInt(1) != 0))
                    }
                }
            }
        }
    }
}
