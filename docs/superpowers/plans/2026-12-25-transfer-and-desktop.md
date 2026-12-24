# Fenrir transfer, Windows interface and Android implementation plan

**Goal.** Deliver verified Windows transfers, a Windows folder workflow, and fast on-device search and repair tools.

**Architecture.** The Windows interface uses the Python transfer engine and the existing ADB connection. The Android app uses its own Kotlin file browser and app-private SQLite index. The backup format remains readable by existing Fenrir releases.

~~~mermaid
flowchart LR
    CLI[Windows CLI] --> Engine[Python transfer engine]
    GUI[Windows transfer interface] --> Engine
    Engine --> ADB[ADB over USB or Wi-Fi]
    Engine --> Backup[Local TAR and manifest]
    ADB --> Files[Android shared storage]
    Phone[Android search and repair] --> Files
    Phone --> Index[On-device SQLite index]
~~~

**Constraints.** Use synthetic files for testing, preserve no-clobber defaults, use GitHub-hosted builds, and keep Android indexing explicitly initiated by the user. Keep the Windows interface local and keep real file data and logs off external services.

## 1. Repair transfers

- [ ] Add a framed ADB shell client in desktop/src/fenrir_storage/adb_shell.py. Open the existing ADB server connection for the selected device. Handle stdin, stdout, stderr and the remote exit status separately and require an explicit exit frame. Use it for Windows binary data in desktop/src/fenrir_storage/device.py. Keep Linux using the existing platform-tools CLI path.
- [ ] Add unittest coverage in desktop/tests for bytes 0 through 255, split frame reads, remote nonzero status, abrupt connection close and simultaneous stderr and stdin. The POCO probe already echoed 16 KiB unchanged with separate stderr and exit code 7 using the framed protocol.
- [ ] In desktop/src/fenrir_storage/transfer.py, check the staged bytes, publish the selection, check the published bytes when requested, and then apply and verify final modification times. Make Device.publish report the newly created directories so timestamp restoration preserves existing directory metadata. Test a read-back that changes modification times and a hash failure that leaves the failure visible.
- [ ] Exercise selective backup and restore with synthetic files on Windows and the POCO. Keep the default rooted-daemon write guard and expose an explicit shared-storage TAR mode that requires the remote shell to report UID 2000. Verify SHA-256 and timestamps independently, then build the wheel on Windows and Ubuntu in Actions and record the results in STATUS.md.

## 2. Windows transfer interface

- [ ] Build a native Windows window with the Python installation's Tk 8.6 toolkit. Use a two-pane folder view, an ADB device selector, and a transfer queue limited to one active job. Use the existing CLI and engine for job execution, with structured progress and cancellation tests. A localhost web app is the fallback if native controls cannot deliver the folder workflow.
- [ ] Implement phone-to-PC backup with folder multi-selection, local destination selection, TAR/direct/hybrid mode selection, verification, a transfer preview and a saved backup catalog. Push sends selected ordinary Windows folders into a chosen shared-storage folder. Restore reuses the existing archive workflow. Keep explicit overwrite confirmation and add isolated tests for each action.
- [ ] Add a launcher and package the interface with the wheel. Verify folder navigation, keyboard selection, preview, progress, cancellation and both transfer directions on Windows. Record the latest artifact in STATUS.md.

## 3. Android search and repair

- [ ] In StorageIndex.kt and MainActivity.kt, make the existing index accessible from a live search input and include filename and relative-path matches. Keep prefix lookups indexed and result counts bounded. Benchmark literal substring matching against a synthetic corpus before choosing the on-device query strategy. Keep manual refresh and an explicit stale-index indicator.
- [ ] Prioritize the Android media picker and MediaStore library. Extend MediaDetails.kt to distinguish missing rows and .nomedia exclusions, preview targeted rescans, and report whether the selected media became visible. Reproduce defects with synthetic media where feasible. Keep permission and SELinux diagnostics read-only.
- [ ] Run Kotlin unit tests, lint, build the APK, and verify its signature in GitHub Actions. Record measured search behavior and any device-specific results in STATUS.md.
