package io.github.docfaizal.fenrirstorage

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import java.nio.file.Path
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.withContext

private enum class Section(val title: String) {
    Home("Fenrir Doctor"),
    Media("MediaStore"),
    Picker("Photo Picker"),
    Dates("Metadata and Dates"),
    Permissions("Permissions and SELinux"),
    Cleanup("Storage Cleanup"),
    Report("Restoration Report"),
}

private data class Confirmation(val title: String, val text: String, val action: () -> Unit)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val storage = StorageFiles(Environment.getExternalStorageDirectory().toPath().toAbsolutePath().normalize())
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(
                background = Color.Black,
                surface = Color(0xff101010),
                surfaceContainer = Color(0xff171717),
                surfaceContainerHigh = Color(0xff171717),
                primary = Color(0xffb9b6ff),
                onPrimary = Color(0xff211c52),
                onBackground = Color(0xffeeeeee),
                onSurface = Color(0xffeeeeee),
                onSurfaceVariant = Color(0xffadadad),
            )) {
                DoctorScreen(storage)
            }
        }
    }

    @Composable
    private fun DoctorScreen(files: StorageFiles) {
        val scope = rememberCoroutineScope()
        var section by remember { mutableStateOf(Section.Home) }
        var folder by remember { mutableStateOf("DCIM") }
        var inspectedPath by remember { mutableStateOf("") }
        var job by remember { mutableStateOf<Job?>(null) }
        var busy by remember { mutableStateOf("") }
        var message by remember { mutableStateOf("") }
        var detail by remember { mutableStateOf("") }
        var rootStatus by remember { mutableStateOf("Root unchecked") }
        var rootReader by remember { mutableStateOf<RootReader?>(null) }
        var report by remember { mutableStateOf<DoctorReport?>(null) }
        var scanResults by remember { mutableStateOf("") }
        var selectedMedia by remember { mutableStateOf(setOf<Path>()) }
        var restoreManifest by remember { mutableStateOf<RestoreManifest?>(null) }
        var manifestCheck by remember { mutableStateOf<ManifestCheck?>(null) }
        var repairResults by remember { mutableStateOf("") }
        var restoreRoot by remember { mutableStateOf("") }
        var undo by remember { mutableStateOf<ReversibleRename?>(null) }
        var confirm by remember { mutableStateOf<Confirmation?>(null) }
        var refreshStorage by remember { mutableIntStateOf(0) }
        val hasStorage = remember(refreshStorage) { Environment.isExternalStorageManager() }

        fun work(label: String, action: suspend () -> Unit) {
            if (job?.isActive == true) return
            message = ""
            busy = label
            job = scope.launch {
                try {
                    action()
                } catch (cancelled: CancellationException) {
                    message = "Operation stopped. Changes already applied remain in place."
                    throw cancelled
                } catch (error: Exception) {
                    message = error.message ?: "The operation could not be completed."
                } finally {
                    busy = ""
                }
            }
        }

        fun selectedPath(): Path = resolveRelative(files, inspectedPath)
        fun runAudit() = work("Checking selected folder") {
            require(hasStorage) { "Enable shared-storage access first." }
            val selection = resolveRelative(files, folder.trimEnd('/'))
            val result = runInterruptible(Dispatchers.IO) { auditRestore(this@MainActivity, files, selection) }
            report = result
            selectedMedia = emptySet()
            section = Section.Report
        }

        val settings = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
            refreshStorage++
        }
        val importManifest = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri != null) work("Reading manifest") {
                val parsed = runInterruptible(Dispatchers.IO) {
                    requireNotNull(contentResolver.openInputStream(uri)) { "Android could not open this manifest." }
                        .use(::parseRestoreManifest)
                }
                restoreManifest = parsed
                manifestCheck = null
                repairResults = ""
            }
        }
        val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
            if (uri != null) work("Checking selected media") {
                detail = runInterruptible(Dispatchers.IO) {
                    contentResolver.openAssetFileDescriptor(uri, "r")?.use {
                        "The system picker returned readable media. Size ${if (it.length >= 0) "${it.length} bytes" else "unavailable"}."
                    } ?: "The system picker returned an item Android could not open."
                }
            }
        }

        fun previewScan(paths: Set<Path>) {
            val preview = paths.sorted()
            confirm = Confirmation("Rescan selected media",
                "Ask Android to re-index ${preview.size} file(s) in the audit selection. Embedded dates will stay intact.") {
                work("Rescanning selected media") {
                    scanResults = withContext(Dispatchers.IO) { scanSelected(this@MainActivity, files, preview) }.toString()
                }
            }
        }

        val available = busy.isEmpty()
        LazyColumn(
            modifier = Modifier.fillMaxSize().background(Color.Black).safeDrawingPadding().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item {
                if (section != Section.Home) TextButton(onClick = { section = Section.Home; detail = "" }) { Text("‹ Fenrir Doctor") }
                Text(section.title, Modifier.padding(top = 8.dp), style = MaterialTheme.typography.headlineSmall)
            }
            if (busy.isNotEmpty()) item {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(busy, Modifier.weight(1f))
                    TextButton(onClick = { job?.cancel() }) { Text("Cancel") }
                }
            }
            if (message.isNotEmpty()) item { Text(message, color = MaterialTheme.colorScheme.error) }
            if (detail.isNotEmpty()) item { Text(detail, style = MaterialTheme.typography.bodyMedium) }
            when (section) {
                Section.Home -> {
                    item {
                        Text("${Build.MANUFACTURER} ${Build.MODEL} · Android ${Build.VERSION.RELEASE}")
                        Text(rootStatus, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    if (!hasStorage) item {
                        OutlinedButton(enabled = available, onClick = {
                            try {
                                settings.launch(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                                    Uri.parse("package:$packageName")))
                            } catch (_: ActivityNotFoundException) {
                                message = "Open Android settings and grant Fenrir Doctor all-files access."
                            }
                        }) { Text("Enable shared-storage access") }
                    }
                    item {
                        OutlinedTextField(folder, { folder = it }, Modifier.fillMaxWidth(), enabled = available,
                            label = { Text("Shared-storage folder") }, singleLine = true)
                        Button(enabled = available && hasStorage, onClick = ::runAudit,
                            modifier = Modifier.padding(top = 8.dp)) { Text("Run Post-Restore Diagnostics") }
                    }
                    items(Section.entries.filter { it != Section.Home }) { item ->
                        HorizontalDivider()
                        TextButton(onClick = { section = item; detail = "" }, modifier = Modifier.fillMaxWidth()) {
                            Text(item.title, modifier = Modifier.fillMaxWidth())
                        }
                    }
                }
                Section.Media -> {
                    val snapshot = report
                    if (snapshot == null) item { Text("Run diagnostics on a shared-storage folder to compare files and the media index.") }
                    else {
                        val candidates = (snapshot.missing + snapshot.staleDates).distinct()
                        item {
                            Text("${candidates.size} missing or outdated item(s) available for rescanning.")
                            Text("${snapshot.stale.size} visible index row(s) refer to files that were not found.")
                            if (snapshot.providerUnavailable) Text("MediaStore visibility could not be confirmed.")
                        }
                        items(snapshot.stale.take(50)) { stale -> Text("Missing file · ${files.root.relativize(stale)}") }
                        items(candidates) { path ->
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Checkbox(
                                    checked = path in selectedMedia, enabled = available,
                                    onCheckedChange = { checked ->
                                        selectedMedia = if (checked) selectedMedia + setOf(path) else selectedMedia - setOf(path)
                                    },
                                )
                                Text(files.root.relativize(path).toString())
                            }
                        }
                        item {
                            Button(enabled = available && selectedMedia.isNotEmpty() && selectedMedia.size <= 1000,
                                onClick = { previewScan(selectedMedia) }) { Text("Review ${selectedMedia.size} selected for rescan") }
                            if (scanResults.isNotEmpty()) Text(scanResults)
                        }
                    }
                }
                Section.Picker -> {
                    item {
                        OutlinedButton(enabled = available, onClick = {
                            picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
                        }) { Text("Test system photo picker") }
                        OutlinedButton(enabled = available, onClick = {
                            try {
                                startActivity(Intent(MediaStore.ACTION_PICK_IMAGES_SETTINGS))
                            } catch (_: ActivityNotFoundException) {
                                message = "This Android build does not expose cloud-provider settings."
                            } catch (_: SecurityException) {
                                message = "Android denied access to photo picker settings."
                            }
                        }) { Text("Open cloud-provider settings") }
                        Text("Android exposes the active provider in system settings. Compare picker availability with the local index and .nomedia exclusions.")
                    }
                    val markers = report?.markers.orEmpty().toList()
                    items(markers) { marker ->
                        Text("Excluded by ${files.root.relativize(marker)}")
                        OutlinedButton(enabled = available && undo == null, onClick = {
                            confirm = Confirmation("Temporarily disable .nomedia",
                                "Rename ${files.root.relativize(marker)} without deleting it. Media under its parent may appear after rescanning. Undo is available in this session.") {
                                work("Changing .nomedia marker") {
                                    undo = runInterruptible(Dispatchers.IO) { changeMarker(files, marker) }
                                    message = "Marker renamed. Run diagnostics again and review files before rescanning."
                                }
                            }
                        }) { Text("Review marker change") }
                    }
                }
                Section.Dates -> {
                    item {
                        PathField(inspectedPath, { inspectedPath = it }, available)
                        OutlinedButton(enabled = available && hasStorage && inspectedPath.isNotBlank(), onClick = {
                            work("Reading embedded and indexed dates") {
                                detail = runInterruptible(Dispatchers.IO) {
                                    mediaDetails(contentResolver, files, StorageEntry(selectedPath(), false))
                                }
                            }
                        }) { Text("Inspect file dates") }
                        HorizontalDivider()
                        OutlinedButton(enabled = available, onClick = { importManifest.launch(arrayOf("application/json", "text/plain", "application/octet-stream")) }) {
                            Text("Import Fenrir manifest")
                        }
                    }
                    restoreManifest?.let { manifest ->
                        item {
                            Text("${manifest.files.size} file entries · original source hashes ${if (manifest.sourceVerified) "compared" else "unchecked"}")
                            OutlinedTextField(restoreRoot, { restoreRoot = it; manifestCheck = null },
                                Modifier.fillMaxWidth(), enabled = available, singleLine = true,
                                label = { Text("Restore destination (blank for shared-storage root)") })
                            Button(enabled = available && hasStorage, onClick = {
                                work("Checking restored bytes and timestamps") {
                                    val destination = if (restoreRoot.isBlank()) files.root else resolveRelative(files, restoreRoot.trimEnd('/'))
                                    manifestCheck = runInterruptible(Dispatchers.IO) { checkManifest(files, destination, manifest) }
                                }
                            }) { Text("Verify restored files") }
                        }
                    }
                    val check = manifestCheck
                    if (check != null) {
                        item {
                            Text(check.summary())
                            val changes = check.timestamps.take(1000)
                            OutlinedButton(enabled = available && changes.isNotEmpty(), onClick = {
                                confirm = Confirmation("Restore original modification times",
                                    "Recheck bytes, update timestamps for ${changes.size} verified file(s), and rescan affected media. Embedded dates stay intact.") {
                                    work("Repairing confirmed timestamps") {
                                        val repair = runInterruptible(Dispatchers.IO) { applyTimestamps(files, changes) }
                                        manifestCheck = null
                                        repairResults = "${repair.updated} exact · ${repair.rounded} rounded · ${repair.failures.size} failed"
                                        if (repair.media.isNotEmpty()) {
                                            repairResults += " · " + withContext(Dispatchers.IO) {
                                                scanSelected(this@MainActivity, files, repair.media).toString()
                                            }
                                        }
                                    }
                                }
                            }) { Text("Review ${changes.size} timestamp changes") }
                        }
                        items(check.timestamps.take(25)) { change ->
                            Text("${files.root.relativize(change.path)}\n${change.current} → ${change.source.modified}")
                        }
                        items(check.differences.take(25)) { Text(it) }
                    }
                    if (repairResults.isNotEmpty()) item { Text(repairResults) }
                }
                Section.Permissions -> {
                    item {
                        Text(rootStatus)
                        PathField(inspectedPath, { inspectedPath = it }, available)
                        OutlinedButton(enabled = available && rootStatus == "Root unchecked", onClick = {
                            work("Checking optional root access") {
                                val reader = RootReader(cacheDir, files.root)
                                val verified = runInterruptible(Dispatchers.IO) {
                                    try { reader.check(); true } catch (cancelled: InterruptedException) {
                                        throw cancelled
                                    } catch (_: Exception) { false }
                                }
                                rootReader = if (verified) reader else null
                                rootStatus = if (verified) "Root verified (UID 0)" else "Root unavailable or denied"
                            }
                        }) { Text("Check optional root access") }
                        OutlinedButton(enabled = available && hasStorage && inspectedPath.isNotBlank(), onClick = {
                            work("Inspecting permissions") {
                                detail = runInterruptible(Dispatchers.IO) { inspectPermissions(files, selectedPath(), rootReader) }
                            }
                        }) { Text("Inspect permissions and label") }
                        Text("Shared storage supplies owner and mode information through Android. Repair requires an app-specific expected state.")
                    }
                }
                Section.Cleanup -> {
                    val candidates = report?.cleanup.orEmpty()
                    item { Text(if (report == null) "Run diagnostics to preview cleanup candidates." else "${candidates.size} candidates for review. Folder names alone cannot establish whether data is safe to remove.") }
                    items(candidates) { item ->
                        Column {
                            Text(files.root.relativize(item.path).toString())
                            Text(item.reason, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (item.canQuarantine) OutlinedButton(enabled = available && undo == null, onClick = {
                                confirm = Confirmation("Quarantine a previous transfer stage",
                                    "Rename ${files.root.relativize(item.path)} without deleting files. Close any active Fenrir transfer to this directory first.") {
                                    work("Quarantining selected stage") {
                                        undo = runInterruptible(Dispatchers.IO) { quarantineStage(files, item.path) }
                                        message = "Stage renamed. Undo restores its previous name."
                                    }
                                }
                            }) { Text("Review quarantine") }
                        }
                    }
                }
                Section.Report -> {
                    item { Text(report?.summary(files.root) ?: "Run diagnostics to create a restoration report.") }
                    if (scanResults.isNotEmpty()) item { Text(scanResults) }
                    if (repairResults.isNotEmpty()) item { Text(repairResults) }
                    manifestCheck?.let { check -> item { Text(check.summary()) } }
                }
            }
            undo?.let { rename ->
                item {
                    OutlinedButton(enabled = available, onClick = {
                        work("Undoing change") {
                            runInterruptible(Dispatchers.IO) { undoRename(files, rename) }
                            undo = null
                            message = "Original name restored."
                        }
                    }) { Text("Undo last rename") }
                }
            }
            item { HorizontalDivider(Modifier.padding(top = 10.dp, bottom = 16.dp)) }
        }

        confirm?.let { request ->
            AlertDialog(
                onDismissRequest = { confirm = null },
                title = { Text(request.title) },
                text = { Text(request.text) },
                confirmButton = { TextButton(onClick = { confirm = null; request.action() }) { Text("Confirm") } },
                dismissButton = { TextButton(onClick = { confirm = null }) { Text("Cancel") } },
            )
        }
    }
}

@Composable
private fun PathField(path: String, update: (String) -> Unit, available: Boolean) {
    OutlinedTextField(path, update, Modifier.fillMaxWidth(), enabled = available, singleLine = true,
        label = { Text("File or folder relative to shared storage") })
}
