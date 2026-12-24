# Fenrir Storage

A lightweight, high-performance, root-aware Android file management, migration, metadata preservation and storage repair toolkit.

See [STATUS.md](STATUS.md) for the current CLI and Android build results.

## Intended capabilities

- High-speed selective ADB + TAR streaming over USB or wireless ADB, plus direct uncompressed ADB transfers for ROM Shifter and FrostBackup.
- Optional root, safe backup and restore, and exact file-content preservation along with EXIF, XMP, video metadata and modification timestamps.
- MediaStore diagnostics and selective rescanning, photo picker and cloud media integration troubleshooting, and file ownership, permissions and SELinux diagnostics.
- Fast file browsing and management, with optional indexed search and incremental synchronization planned for later.

The reference setup is a POCO X7 Pro with Dimensity 8400 Ultra, UFS 4.0, USB 2.0 and HyperOS on Android 15 or newer, paired with a Windows 11 laptop. KernelSU root is optional where available.

## Build and install

- Run **Android APK** or **Python CLI** from [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions). The Android job compiles, runs filesystem unit tests, lints and checks the debug APK signature. Python jobs test the installed wheel on Windows and Ubuntu.
- Download the debug APK or Python wheel from **Artifacts** in a run. Extract the archive before using the artifact.
- In an active Python virtual environment, run **python -m pip install ./desktop** from the repository root, or install the downloaded wheel with pip. Run **fenrir-storage doctor** to check ADB.
- Clone or open this same GitHub repository on another computer or smartphone. Read AGENTS.md and STATUS.md before making changes.

## Transfer engine

Each selected folder gets its own uncompressed TAR and JSON manifest. Keep both files together. TAR streams through ADB without local extraction. Direct mode uses uncompressed ADB pull and push and temporarily materializes the selected files on the computer. Hybrid mode uses direct mode for Shifter, ROM Shifter and FrostBackup paths and TAR elsewhere. Supply **--direct-select** to set different relative prefixes.

**--resume** reuses verified backup archives and restarts an interrupted folder. During restore it accepts matching files from an earlier run. Restore verifies the archives before writing, stages data under the chosen destination, checks the staged files against their SHA-256 hashes and publishes with overwrite protection. Use **--dry-run** to preview selections, **--verify-source** for an independent device-side source hash and **--verify-restored** for a second read of the published files. Use **--overwrite** only for deliberate replacement.

Root is optional for TAR backup from primary shared storage. Restoration uses the ordinary ADB shell. File SHA-256 verification covers embedded EXIF, XMP and video metadata. The manifest records filesystem modification timestamps at the precision returned by Android. **--media-store** records source dates separately when the shell can read them. Filesystem creation dates, MediaStore DATE_ADDED and OEM Gallery records depend on the destination system.

### Isolated USB or wireless test on Windows

Select the POCO serial from **adb devices**. For wireless debugging, pair and connect through ADB first, then use the connected IP:port as the serial.

~~~powershell
$serial = '<serial from adb devices>'
$fixture = 'Download/Fenrir-test-' + [guid]::NewGuid().ToString('N')
$source = "$fixture/Source/Camera"
$destination = "$fixture/Restored"
$backup = Join-Path $PWD ('fenrir-backup-' + [guid]::NewGuid().ToString('N'))
adb -s $serial shell "mkdir -p '/storage/emulated/0/$source' '/storage/emulated/0/$destination' && printf 'Fenrir fixture\n' > '/storage/emulated/0/$source/sample.txt'"
fenrir-storage backup --serial $serial --output $backup --select $source --verify-source
fenrir-storage verify --output $backup
fenrir-storage restore --serial $serial --output $backup --select $source --destination $destination --dry-run
fenrir-storage restore --serial $serial --output $backup --select $source --destination $destination --verify-restored
adb -s $serial shell "sha256sum '/storage/emulated/0/$source/sample.txt' '/storage/emulated/0/$destination/$source/sample.txt'"
~~~

The two printed hashes should match. To test direct mode, use a fresh backup and destination and add **--mode direct** to backup and restore.

## Android app

- **Allow storage** opens Android's all-files access setting. Long-press an item to start selecting, tap more items to extend the selection, and choose an action above the file list.
- **Copy** and **Move** stage a selection. Browse to the destination and tap **Paste** to preview and confirm. Copies set modification times at the destination's supported precision. Existing destination files are protected.
- **Root off** requests optional read-only root browsing for primary shared storage. Root details show mode, numeric ownership and SELinux context where available.
- **Index** builds or refreshes a local name-prefix index when requested. Search uses the last completed snapshot. It can include stale entries until the next refresh.
- **Details** shows file timestamps and available EXIF and MediaStore dates. **Rescan** previews the selected media files before requesting a MediaStore scan.
- **Media** compares the current folder's image files with visible MediaStore rows, flags inherited .nomedia exclusions and opens the system photo picker or its cloud provider settings. Review missing rows and choose specific files before requesting a scan.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
