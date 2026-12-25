# Fenrir Storage

Fenrir Desktop is a native Rust and egui application for selective Android backup and restore. Fenrir Doctor is a separate Kotlin app for checking a restored folder on Android.

Start with the [project handoff](handoff.md) for reusable components, current verification, and artifact locations. The user has paused app development while deciding what to carry forward.

## Try the Windows browser

1. Download and extract the [Fenrir Desktop Windows x64 prerelease](https://github.com/docfaizal/Fenrir-Storage/releases/tag/fenrir-desktop-v0.3.0). For phone testing, use the official [ADB Platform Tools](https://developer.android.com/tools/releases/platform-tools) on PATH, set `FENRIR_ADB` to the full path to `adb.exe`, or place the official `platform-tools` folder beside `Fenrir.exe`.
2. Start `Fenrir.exe` without a phone attached. Use **This PC**, the breadcrumb, or **Choose folder** in the Windows pane. Drag the center divider and scroll both panes independently. Double-click a directory name to enter it and use **Back** or **Up** to return.
3. Connect an authorized test device. Accept the USB debugging prompt if needed and check the toolbar’s device name, Android version, transport and root status. **Device details** shows the raw model and serial, readable storage paths and TAR support. Root is optional. A denied or timed-out root prompt is not repeated in the same session.
4. In a small synthetic directory, expand using a chevron, check a parent, then uncheck a child and confirm the parent shows a dash. Click **Size** to measure the selection. Exercise **All** and **Clear**, and check that Windows selection stays independent. **Settings** controls hidden items for each pane and interface scaling.
5. Unplug and reconnect to check that the Android pane updates while the Windows pane stays usable. Reopen the same folder to check session caching. Select **History** for per-listing timings and the current Windows folder’s backup records.

In a file list, use the arrow keys to move or expand, Enter to open, Space to check, Backspace to go back, and Ctrl+A or Ctrl+Shift+A to select or clear the current list.

The Python workspace, transfer implementation and tests are preserved on the [legacy branch](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop). See [AGENTS.md](AGENTS.md) for the cloud build and exact-commit artifact retrieval workflow and [STATUS.md](STATUS.md) for results.

## Back up and restore isolated test data

1. Create separate source and restore folders on an authorized test device and a new backup folder on Windows. Use a large archive, thousands of small files, a hidden file, an empty directory, a Unicode filename, case-only collisions, and a photo with a known EXIF date. Record fixture sizes, original dates and SHA-256 hashes. Keep any valuable data outside these locations.
2. Check the Android source items and open the Windows destination. Use **Backup →**, choose TAR stream and enable source hash comparison. Check the completed snapshot, its `files` directory and `fenrir-manifest.json`. Windows-incompatible filenames have reversible manifest mappings. A `.incomplete` snapshot has not been published as a completed backup.
3. Open the separate Android restore directory in shared storage. Select the complete Windows snapshot or its checked contents, click **← Restore**, and start with **Stop on conflict**. Confirm the restored names, file hashes, empty directories, timestamps and embedded photo metadata. Repeat with a single large file using Direct ADB. Root-assisted backup uses TAR and only reads rooted storage. Android/data and Android/obb require app-specific restoration.
4. Disconnect during a test restore or cancel it from the transfer bar. Reconnect the same device and use **Resume matching files**. Confirm that already-published matching files are skipped and a conflicting file stops the retry. For backup, repeat the same selection and destination with **Reuse files from an incomplete backup**. Fenrir checks the saved copies again and streams remaining files. Back up again with missing root and check that shared-storage mode still works.
5. Alter a copy of a test backup payload and confirm that manifest verification stops its restore. Re-run against the unchanged source. Verify that **Replace existing files** changes only the selected Android test files and leaves the Windows backup intact.
6. Repeat the equivalent cases over USB and wireless ADB. Use the release executable for timings. Compare against standalone `adb pull -Z`, `adb push -Z` and uncompressed native TAR with the same bytes, file count, storage, transport and verification. Record raw transfer time separately from verification and publication. Run three or more trials and report the median. The 95% target requires physical-device measurements.

## Fenrir Doctor

The [Fenrir Doctor 0.3.0 prerelease](https://github.com/docfaizal/Fenrir-Storage/releases/tag/fenrir-doctor-v0.3.0) provides the optimized, signed APK for Android 15 and newer, with a SHA-256 checksum.

- Grant shared-storage access, enter the isolated restore folder, and run **Post-Restore Diagnostics**. Review missing and dated MediaStore rows, stale references, inaccessible paths and cleanup candidates. Select individual media files to rescan. The result reports both scanner callbacks and visible index rows.
- Use **Photo Picker** to test a system-picked item and open Android’s cloud-provider settings. The app can preview and undo a `.nomedia` rename. After a change, audit again before selecting files for rescan.
- **Metadata and Dates** displays embedded capture dates, file timestamps and available MediaStore dates. Import the completed Fenrir manifest, enter the restore destination and verify the files. The timestamp repair preview only includes files with matching bytes and applies changes after confirmation.
- **Permissions and SELinux** inspects the selected path and can show an optional read-only rooted view. **Storage Cleanup** previews possible leftover files and directories. Quarantine is limited to a selected Fenrir staging directory and can be undone during the session. Neither screen changes system settings or assumes an app’s expected ownership or policy.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
