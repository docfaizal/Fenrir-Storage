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

- Run **Windows** or **Android** in GitHub Actions. For optimized builds, select `profile=release`. The jobs publish seven-day artifacts labeled with their source commit.
- Extract the entire **Fenrir-Desktop-Windows-x64** artifact. Open **fenrir-desktop.exe** to reach the existing transfer workspace. The packaged **workspace/fenrir-storage.exe** also exposes the CLI. Put ADB Platform Tools on PATH or pass an explicit `--adb` path to the CLI.
- The Android artifact contains a debug-signed APK in development mode or an unsigned APK plus SHA-256 checksums in release mode. Install a debug APK manually on an authorized Android 15+ device. A production APK requires your release signing workflow.

## Windows transfer workspace

Open the portable launcher, or run the bundled **workspace/fenrir-storage.exe gui**. The workspace works with an authorized USB or wireless ADB connection.

- **Backup** copies selected phone folders into independent TAR archives and manifests in a Windows backup folder.
- **Push** sends selected ordinary Windows folders to an existing phone folder. **Restore** uses archives already in the backup catalog.
- Preview the source and destination before starting. Select TAR or direct transfer for Push, or TAR, direct or hybrid for archive workflows. This window runs one foreground transfer at a time.
- On a phone with a rooted KernelSU ADB daemon, select **Shell UID** to explicitly drop remote commands to UID 2000 for TAR Push or Restore inside shared storage. Standard writes keep their non-root guard.

## Transfer engine

Each selected folder gets its own uncompressed TAR and JSON manifest. Keep both files together. TAR streams through ADB without local extraction. Direct mode uses uncompressed ADB pull and push and temporarily materializes the selected files on the computer. Hybrid mode uses direct mode for Shifter, ROM Shifter and FrostBackup paths and TAR elsewhere. Supply **--direct-select** to set different relative prefixes.

**--resume** reuses verified backup archives and restarts an interrupted folder. During restore it accepts matching files from an earlier run. Restore verifies the archives before writing, stages data under the chosen destination, checks the staged files against their SHA-256 hashes and publishes with overwrite protection. Use **--dry-run** to preview selections, **--verify-source** for an independent device-side source hash and **--verify-restored** for a second read of the published files. Use **--overwrite** only for deliberate replacement.

Root is optional for TAR backup from primary shared storage. Restoration uses the ordinary ADB shell by default. **--as-shell** explicitly requests UID 2000 for shared-storage TAR writes under a supported rooted KernelSU daemon. File SHA-256 verification covers embedded EXIF, XMP and video metadata. Fenrir applies final-path modification times after integrity checks. **--media-store** records source dates separately when the shell can read them. Filesystem creation dates, MediaStore DATE_ADDED and OEM Gallery records depend on the destination system.

### Isolated USB or wireless test on Windows

Run this from the extracted portable Windows artifact. Select the POCO serial from **adb devices**. For wireless debugging, pair and connect through ADB first, then use the connected IP:port as the serial.

~~~powershell
$fenrir = '.\workspace\fenrir-storage.exe'
$serial = '<serial from adb devices>'
$fixture = 'Download/Fenrir-test-' + [guid]::NewGuid().ToString('N')
$source = "$fixture/Source/Camera"
$destination = "$fixture/Restored"
$backup = Join-Path $PWD ('fenrir-backup-' + [guid]::NewGuid().ToString('N'))
adb -s $serial shell "mkdir -p '/storage/emulated/0/$source' '/storage/emulated/0/$destination' && printf 'Fenrir fixture\n' > '/storage/emulated/0/$source/sample.txt'"
& $fenrir backup --serial $serial --output $backup --select $source --verify-source
& $fenrir verify --output $backup
& $fenrir restore --serial $serial --output $backup --select $source --destination $destination --dry-run
& $fenrir restore --serial $serial --output $backup --select $source --destination $destination --verify-restored
adb -s $serial shell "sha256sum '/storage/emulated/0/$source/sample.txt' '/storage/emulated/0/$destination/$source/sample.txt'"
~~~

The two printed hashes should match. To test direct mode, use a fresh backup and destination and add **--mode direct** to backup and restore.

## Android app

- **Allow storage** opens Android's all-files access setting. Long-press an item to start selecting, tap more items to extend the selection, and choose an action above the file list.
- **Copy** and **Move** stage a selection. Browse to the destination and tap **Paste** to preview and confirm. Copies set modification times at the destination's supported precision. Existing destination files are protected.
- **Root off** requests optional read-only root browsing for primary shared storage. Root details show mode, numeric ownership and SELinux context where available.
- **Index** builds or refreshes a local index when requested. **Search** looks up filenames and paths as you type. It uses the last completed snapshot and flags when changes may have made it stale.
- **Details** shows file timestamps and available EXIF and MediaStore dates. **Rescan** previews the selected media files before requesting a MediaStore scan.
- **Media** compares the current folder's images and videos with visible MediaStore rows, flags inherited .nomedia exclusions and opens the system photo picker or its cloud provider settings. Review missing rows and choose specific files before requesting a scan. Fenrir checks which rows are visible after the scan completes.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
