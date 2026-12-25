# Fenrir Storage status

## Native desktop rebuild

- `rust-rebuild` replaces the Rust launcher and Python workspace with a single Fenrir.exe. The prior source, tests, build results and POCO transfer measurements are preserved on [legacy/python-desktop](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop).
- Backup browses a selected authorized device, checks root and read capabilities, and measures explicitly selected Android folders. Restore browses Windows backup directories and selects an Android destination. History reads recognized legacy backup records for the chosen directory and displays session events.
- Backup and Restore transfer actions are disabled. Legacy archives can be selected as units. Individual archive contents and SHA-256 verification are deferred.
- The previous optimized package contained 1,000 files on disk, including its checksum manifest, totaling 32,366,462 bytes unpacked and 14,003,987 bytes as a GitHub artifact. Its Tcl and Tk data directories contributed 921 files. The rebuild distributes the native executable, licenses and build provenance. It uses an existing official ADB installation or recognizes Platform Tools placed beside the application.
- Windows CI uses the existing hosted workflow, pinned Rust lockfile, path routing, development and release profiles, and commit-specific artifact collection. The artifact's file inventory is uploaded in the Windows test reports.

## Android

- The Android implementation and CI remain on the existing code. The last [debug validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736341314) and [R8 release validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576747) passed eight unit tests and lint. The release APK is unsigned.
- On-device Android search and media behavior still need authorization and verification with isolated test data.

## Next

- With authorization, follow the physical-device checks in README.md. Validate native folder dialogs, USB and wireless status changes, optional root prompts and folder browsing on the Windows machine and POCO.
- Port transfer execution, cancellation, verification and persisted run history in a later milestone. Use the legacy transfer logic and tests as references.
