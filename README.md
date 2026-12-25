# Fenrir Storage

Fenrir Desktop is a native Windows application for browsing connected Android storage and inspecting local backup sets. The desktop rebuild uses Rust and egui. The Android application continues to build separately.

## Try the Windows browser

1. With testing authorized, extract the `Fenrir-Desktop-Windows-x64` artifact for the intended commit. Use the official [ADB Platform Tools](https://developer.android.com/tools/releases/platform-tools) already on PATH, set `FENRIR_ADB` to the full path to `adb.exe`, or place the official `platform-tools` folder beside `Fenrir.exe`. Keep ADB's companion DLLs alongside `adb.exe`.
2. Start `Fenrir.exe`. Connect an Android device over USB or use an existing authorized Wireless debugging connection. Select the device under **Backup** and accept the Android debugging prompt if it appears. Watch for the optional root manager prompt. A denied or timed-out root check is retried only after restarting Fenrir.
3. Expand a small synthetic folder under **Shared storage**, check several folders, and click **Measure selection**. Android estimates use allocated space. **Root storage** appears enabled only when the selected device passes the `uid=0` and private directory access checks.
4. Unplug and reconnect to check device status and revalidation. Use **Refresh devices** if live notifications are unavailable. With two devices, switch the selector and confirm that the folder tree and Android version update.
5. In **Restore**, pick an existing local backup directory, expand its tree, and select an Android destination. Use **History** to inspect recognized legacy archives, interruption markers, invalid records and the session log. Legacy archive records can be selected as units. Both transfer buttons are disabled during this browsing milestone.

The Python workspace, transfer implementation and tests are preserved on the [legacy branch](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop). See [AGENTS.md](AGENTS.md) for the cloud build and exact-commit artifact retrieval workflow and [STATUS.md](STATUS.md) for results.

## Android app

- **Allow storage** opens Android's all-files access setting. Long-press an item to start selecting, tap more items to extend the selection, and choose an action above the file list.
- **Copy** and **Move** stage a selection. Browse to the destination and tap **Paste** to preview and confirm. Copies set modification times at the destination's supported precision. Existing destination files are protected.
- **Root off** requests optional read-only root browsing for primary shared storage. Root details show mode, numeric ownership and SELinux context where available.
- **Index** builds or refreshes a local index when requested. **Search** looks up filenames and paths as you type. It uses the last completed snapshot and flags when changes may have made it stale.
- **Details** shows file timestamps and available EXIF and MediaStore dates. **Rescan** previews the selected media files before requesting a MediaStore scan.
- **Media** compares the current folder's images and videos with visible MediaStore rows, flags inherited .nomedia exclusions and opens the system photo picker or its cloud provider settings. Review missing rows and choose specific files before requesting a scan. Fenrir checks which rows are visible after the scan completes.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
