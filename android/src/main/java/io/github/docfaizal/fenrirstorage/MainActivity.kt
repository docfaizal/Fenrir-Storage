package io.github.docfaizal.fenrirstorage

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Bundle
import android.os.Environment
import android.os.StatFs
import android.provider.MediaStore
import android.provider.Settings
import android.text.format.Formatter
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckedTextView
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import java.nio.file.Files
import java.nio.file.LinkOption.NOFOLLOW_LINKS
import java.nio.file.Path
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class MainActivity : Activity() {
    private val worker = Executors.newSingleThreadExecutor()
    private val files by lazy { StorageFiles(Environment.getExternalStorageDirectory().toPath().normalize()) }
    private val index by lazy { StorageIndex(applicationContext, files.root) }
    private val rootReader by lazy { RootReader(cacheDir, files.root) }
    private var rootMode = false
    private var busy = false
    private var waitingForAccess = false
    private var clipboard: Pair<List<StorageEntry>, Boolean>? = null
    private lateinit var current: Path
    private lateinit var pathLabel: TextView
    private lateinit var status: TextView
    private lateinit var actionBar: LinearLayout
    private lateinit var browser: ArrayAdapter<StorageEntry>
    private val selected = linkedSetOf<StorageEntry>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        current = files.root
        pathLabel = TextView(this).apply { textSize = 19f; setPadding(16, 14, 16, 6) }
        status = TextView(this).apply { setPadding(16, 6, 16, 12) }
        actionBar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        browser = object : ArrayAdapter<StorageEntry>(this, android.R.layout.simple_list_item_multiple_choice) {
            override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
                val row = super.getView(position, convertView, parent) as CheckedTextView
                val entry = requireNotNull(getItem(position))
                row.text = if (entry.directory) "${entry.name}/" else entry.name
                row.isChecked = entry in selected
                return row
            }
        }
        val list = ListView(this).apply {
            adapter = browser
            setOnItemClickListener { _, _, position, _ ->
                if (!busy) {
                    val entry = requireNotNull(browser.getItem(position))
                    if (selected.isNotEmpty()) toggle(entry)
                    else if (entry.directory) browse(entry.path) else inspect(entry)
                }
            }
            setOnItemLongClickListener { _, _, position, _ ->
                if (!busy) toggle(requireNotNull(browser.getItem(position)))
                true
            }
        }
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(pathLabel)
            addView(HorizontalScrollView(context).apply {
                isHorizontalScrollBarEnabled = false
                addView(actionBar)
            })
            addView(list, LinearLayout.LayoutParams(-1, 0, 1f))
            addView(status)
            setOnApplyWindowInsetsListener { view, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                insets
            }
        }
        setContentView(layout)
        browse(current)
    }

    override fun onResume() {
        super.onResume()
        if (waitingForAccess) {
            waitingForAccess = false
            if (Environment.isExternalStorageManager()) browse(current)
        }
    }

    override fun onDestroy() {
        worker.shutdownNow()
        super.onDestroy()
    }

    private fun browse(target: Path) {
        if (!rootMode && !Environment.isExternalStorageManager()) {
            pathLabel.text = "Shared storage"
            status.text = "Grant all-files access to browse, or enable root for read-only browsing."
            refreshActions()
            return
        }
        val root = rootMode
        work("Reading folder…", { if (root) rootReader.list(target) else files.list(target) }) { entries ->
            current = target
            selected.clear()
            browser.clear()
            browser.addAll(entries)
            pathLabel.text = if (target == files.root) "Shared storage" else files.root.relativize(target).toString()
            status.text = if (entries.isEmpty()) "Empty folder" else "${entries.size} items"
            refreshActions()
        }
    }

    private fun toggle(entry: StorageEntry) {
        if (!selected.add(entry)) selected.remove(entry)
        browser.notifyDataSetChanged()
        refreshActions()
    }

    private fun refreshActions() {
        actionBar.removeAllViews()
        if (busy) return
        if (selected.isNotEmpty()) {
            addAction("Clear") { selected.clear(); browser.notifyDataSetChanged(); refreshActions() }
            if (selected.size == 1) addAction("Details") { inspect(selected.first()) }
            if (!rootMode) {
                addAction("Copy") { chooseTransfer(false) }
                addAction("Move") { chooseTransfer(true) }
                if (selected.size == 1) addAction("Rename", ::rename)
                addAction("Delete", ::delete)
                addAction("Rescan", ::rescan)
            }
            return
        }
        if (current != files.root) addAction("Up") { browse(current.parent) }
        if (!rootMode && clipboard != null) addAction("Paste", ::paste)
        if (!Environment.isExternalStorageManager() && !rootMode) addAction("Allow storage", ::requestStorage)
        addAction("Storage", ::diagnostics)
        addAction(if (rootMode) "Root on" else "Root off", ::toggleRoot)
        if (!rootMode && Environment.isExternalStorageManager()) {
            addAction("Media", ::auditMedia)
            addAction("Index", ::indexMenu)
        }
    }

    private fun addAction(label: String, action: () -> Unit) {
        actionBar.addView(Button(this).apply {
            text = label
            isAllCaps = false
            setOnClickListener { action() }
        })
    }

    private fun requestStorage() {
        val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:$packageName"))
        waitingForAccess = true
        startActivity(intent)
    }

    private fun toggleRoot() {
        if (rootMode) {
            rootMode = false
            browser.clear()
            browse(files.root)
        } else {
            confirm("Enable root browsing?", "Fenrir will request root to list and inspect files in primary shared storage.") {
                work("Checking root…", rootReader::check) {
                    rootMode = true
                    browse(files.root)
                }
            }
        }
    }

    private fun diagnostics() {
        val root = rootMode
        work("Checking storage…", {
            val block = StatFs(files.root.toString())
            val available = Formatter.formatFileSize(this, block.availableBytes)
            val total = Formatter.formatFileSize(this, block.totalBytes)
            "Available  $available of $total\n" +
                "Storage state  ${Environment.getExternalStorageState()}\n" +
                "All-files access  ${Environment.isExternalStorageManager()}\n" +
                "Root browsing  ${if (root) "read-only" else "off"}"
        }) { message("Storage diagnostics", it) }
    }

    private fun chooseTransfer(move: Boolean) {
        clipboard = selected.toList() to move
        selected.clear()
        browser.notifyDataSetChanged()
        status.text = "Open a destination folder and tap Paste."
        refreshActions()
    }

    private fun paste() {
        val (entries, move) = clipboard ?: return
        val destination = current
        val action = if (move) "Move" else "Copy"
        confirm("$action ${entries.size} selected items?", "Destination  $destination") {
            work("$action in progress…", { files.transfer(entries, destination, move) }) {
                clipboard = null
                browse(destination)
            }
        }
    }

    private fun rename() {
        val entry = selected.singleOrNull() ?: return
        val target = current
        val input = EditText(this).apply { setSingleLine(true); setText(entry.name); selectAll() }
        AlertDialog.Builder(this).setTitle("Rename").setView(input).setNegativeButton("Cancel", null)
            .setPositiveButton("Rename") { _, _ ->
                val name = input.text.toString()
                work("Renaming…", { files.rename(entry, name) }) { browse(target) }
            }.show()
    }

    private fun delete() {
        val entries = selected.toList()
        val target = current
        confirm("Permanently delete ${entries.size} items?", preview(entries)) {
            work("Deleting selected items…", { files.delete(entries) }) { browse(target) }
        }
    }

    private fun inspect(entry: StorageEntry) {
        val root = rootMode
        work("Reading metadata…", {
            if (root) rootReader.details(entry.path) else mediaDetails(contentResolver, files, entry)
        }) { message(entry.name, it) }
    }

    private fun rescan() {
        rescan(selected.filter { !it.directory && mediaType(it.path) != null })
    }

    private fun rescan(entries: List<StorageEntry>) {
        if (entries.isEmpty() || entries.size > 512) {
            message("Rescan files", "Select between 1 and 512 image, video or audio files.")
            return
        }
        confirm("Rescan ${entries.size} media files?", preview(entries)) {
            work("Checking selected paths…", {
                entries.map {
                    val path = files.checked(it.path)
                    require(Files.isRegularFile(path, NOFOLLOW_LINKS)) { "A selected file is unavailable." }
                    path.toString()
                }.toTypedArray()
            }) { paths ->
                val completed = AtomicInteger()
                val indexed = AtomicInteger()
                status.text = "Scanning selected media…"
                MediaScannerConnection.scanFile(this, paths, null) { _, uri ->
                    if (uri != null) indexed.incrementAndGet()
                    if (completed.incrementAndGet() == paths.size) runOnUiThread {
                        if (!isDestroyed) status.text = "MediaStore accepted ${indexed.get()} of ${paths.size} files."
                    }
                }
            }
        }
    }

    private fun auditMedia() {
        val folder = current
        work("Checking local media…", { auditFolderMedia(contentResolver, files, folder) }) { report ->
            fun visibility(value: Boolean?) = when (value) {
                true -> "visible"
                false -> "no visible rows"
                null -> "unavailable"
            }
            val detail = buildString {
                appendLine("Primary storage images  ${visibility(report.localImagesVisible)}")
                appendLine("Primary storage videos  ${visibility(report.localVideosVisible)}")
                appendLine("Recognized images in this folder  ${report.folderImages}")
                appendLine("Images with no visible MediaStore row  ${report.missing?.size ?: "unavailable"}")
                report.marker?.let { appendLine(".nomedia  ${files.root.relativize(it)}") }
                appendLine()
                append("Open the system picker to check its contents or settings to see the selected cloud provider.")
            }
            val dialog = AlertDialog.Builder(this).setTitle("Media and photo picker diagnostics").setMessage(detail)
                .setNegativeButton("Open picker") { _, _ -> openPicker(settings = false) }
                .setNeutralButton("Cloud settings") { _, _ -> openPicker(settings = true) }
            if (report.marker == null && !report.missing.isNullOrEmpty()) {
                dialog.setPositiveButton("Review missing") { _, _ -> reviewMissing(report.missing) }
            }
            dialog.show()
        }
    }

    @Suppress("DEPRECATION")
    private fun openPicker(settings: Boolean) {
        try {
            if (settings) startActivity(Intent(MediaStore.ACTION_PICK_IMAGES_SETTINGS))
            else startActivityForResult(Intent(MediaStore.ACTION_PICK_IMAGES).setType("image/*"), 1)
        } catch (_: ActivityNotFoundException) {
            message("Photo picker", "This Android build does not expose that screen.")
        } catch (_: SecurityException) {
            message("Photo picker", "Android denied access to that screen.")
        }
    }

    private fun reviewMissing(missing: List<StorageEntry>) {
        val visible = missing.take(512)
        val choices = BooleanArray(visible.size)
        AlertDialog.Builder(this).setTitle("Images without a visible row · up to 512")
            .setMultiChoiceItems(visible.map { it.name }.toTypedArray(), choices) { _, item, checked ->
                choices[item] = checked
            }.setNegativeButton("Cancel", null)
            .setPositiveButton("Preview scan") { _, _ -> rescan(visible.filterIndexed { index, _ -> choices[index] }) }
            .show()
    }

    private fun indexMenu() {
        AlertDialog.Builder(this).setTitle("Local name index")
            .setItems(arrayOf("Search by name prefix", "Build or refresh index")) { _, choice ->
                if (choice == 0) search() else confirm("Refresh the local index?",
                    "Fenrir will scan accessible names in shared storage once on this device.") {
                    work("Indexing file names…", index::rebuild) { (count, skipped) ->
                        status.text = "Indexed $count names · $skipped inaccessible paths"
                    }
                }
            }.show()
    }

    private fun search() {
        val input = EditText(this).apply { hint = "Start of a name"; setSingleLine(true) }
        AlertDialog.Builder(this).setTitle("Search index").setView(input).setNegativeButton("Cancel", null)
            .setPositiveButton("Search") { _, _ ->
                val text = input.text.toString()
                work("Searching local index…", { index.find(text) }) { matches ->
                    if (matches.isEmpty()) message("Search index", "No matching names.")
                    else AlertDialog.Builder(this).setTitle("Matches · up to 200")
                        .setItems(matches.map { files.root.relativize(it.path).toString() }.toTypedArray()) { _, pos ->
                            val entry = matches[pos]
                            if (entry.directory) browse(entry.path) else inspect(entry)
                        }.show()
                }
            }.show()
    }

    private fun <T> work(label: String, action: () -> T, completed: (T) -> Unit) {
        if (busy) return
        busy = true
        status.text = label
        refreshActions()
        worker.execute {
            val result = runCatching(action)
            runOnUiThread {
                if (isDestroyed || isFinishing) return@runOnUiThread
                busy = false
                refreshActions()
                result.onSuccess {
                    status.text = ""
                    completed(it)
                }.onFailure { error ->
                    status.text = if (error is InterruptedException) "Operation interrupted."
                    else error.message ?: "Storage operation failed."
                }
            }
        }
    }

    private fun preview(entries: List<StorageEntry>): String =
        entries.take(12).joinToString("\n") { files.root.relativize(it.path).toString() } +
            if (entries.size > 12) "\n…and ${entries.size - 12} more" else ""

    private fun confirm(title: String, detail: String, action: () -> Unit) {
        AlertDialog.Builder(this).setTitle(title).setMessage(detail).setNegativeButton("Cancel", null)
            .setPositiveButton("Continue") { _, _ -> action() }.show()
    }

    private fun message(title: String, text: String) {
        AlertDialog.Builder(this).setTitle(title).setMessage(text).setPositiveButton("Close", null).show()
    }
}
