# Fenrir Storage

Fenrir Desktop is a native Windows application for browsing connected Android storage and inspecting local backup sets. The desktop rebuild uses Rust and egui. The Android application continues to build separately.

## Try the Windows browser

1. With testing authorized, extract the `Fenrir-Desktop-Windows-x64` artifact for the intended commit. Use the official [ADB Platform Tools](https://developer.android.com/tools/releases/platform-tools) on PATH, set `FENRIR_ADB` to the full path to `adb.exe`, or place the official `platform-tools` folder beside `Fenrir.exe`.
2. Start `Fenrir.exe` without a phone attached. Use **This PC**, the breadcrumb, or **Choose folder** in the Windows pane. Drag the center divider and scroll both panes independently. Double-click a directory name to enter it and use **Back** or **Up** to return.
3. Connect an authorized test device. Accept the USB debugging prompt if needed and check the toolbar’s device name, Android version, transport and root status. **Device details** shows the raw model and serial, readable storage paths and TAR support. Root is optional. A denied or timed-out root prompt is not repeated in the same session.
4. In a small synthetic directory, expand using a chevron, check a parent, then uncheck a child and confirm the parent shows a dash. Click **Size** to measure the selection. Exercise **All** and **Clear**, and check that Windows selection stays independent. **Settings** controls hidden items for each pane and interface scaling.
5. Unplug and reconnect to check that the Android pane updates while the Windows pane stays usable. Reopen the same folder to check session caching. Select **History** for per-listing timings and any legacy records in the current Windows directory. Both transfer arrows remain disabled during the browsing milestone.

In a file list, use the arrow keys to move or expand, Enter to open, Space to check, Backspace to go back, and Ctrl+A or Ctrl+Shift+A to select or clear the current list.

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
