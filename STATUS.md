# Fenrir Storage status

## Native desktop rebuild

- `rust-rebuild` replaces the Rust launcher and Python workspace with a single Fenrir.exe. The prior source, tests, build results and POCO transfer measurements are preserved on [legacy/python-desktop](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop).
- Backup browses a selected authorized device, checks root and read capabilities, and measures explicitly selected Android folders. Restore browses Windows backup directories and selects an Android destination. History reads recognized legacy backup records for the chosen directory and displays session events.
- Backup and Restore transfer actions are disabled. Legacy archives can be selected as units. Individual archive contents and SHA-256 verification are deferred.
- The previous optimized package contained 1,000 files on disk, including its checksum manifest, totaling 32,366,462 bytes unpacked and 14,003,987 bytes as a GitHub artifact. Its Tcl and Tk data directories contributed 921 files. The rebuild distributes the native executable, licenses and build provenance. It uses an existing official ADB installation or recognizes Platform Tools placed beside the application.
- Windows CI uses the existing hosted workflow, pinned Rust lockfile, path routing, development and release profiles, and commit-specific artifact collection. The artifact's file inventory is uploaded in the Windows test reports.

## Verified Windows artifact

- Build commit [40d475f](https://github.com/docfaizal/Fenrir-Storage/commit/40d475f45d41cfe83ff5e7ea816336c8e0cd333e) passed [Windows development CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51742107386). The hosted job passed rustfmt, Clippy, all 16 tests, the native build and portable packaging. The simulated cases cover device states, multiple transports, reconnect, root authorization and timeouts, loss of transport during a root check, binary folder response framing and folder browsing.
- The downloaded artifact matched the build commit and CI file inventory. It contains four files totaling 11,730,960 bytes unpacked. The downloaded GitHub artifact was 4,019,402 bytes compressed. Fenrir.exe is 10,708,480 bytes. Its PE header identifies an x64 Windows GUI application, and its import table contains only Windows system DLLs.
- Fenrir.exe SHA-256 is `760c4e6e95e32a4b936b681a29f8c1f353a1aefc1a662be34baa2dc3d75c5688`. The artifact collector stored the exact run under `Artifacts/Windows/Fenrir-Storage/40d475f45d41cfe83ff5e7ea816336c8e0cd333e/51742107386-1`. The matching `Artifacts/Logs` directory contains the test report and portable file inventory.
- The [first implementation run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51741259354) failed Clippy on a redundant catalog branch. The correction passed on the following validation and remained green in the final packaged build. The application has yet to be launched on the local Windows machine or exercised on a physical device.

## Android

- The Android implementation and CI remain on the existing code. The last [debug validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736341314) and [R8 release validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576747) passed eight unit tests and lint. The release APK is unsigned.
- On-device Android search and media behavior still need authorization and verification with isolated test data.

## Next

- With authorization, follow the physical-device checks in README.md. Validate native folder dialogs, USB and wireless status changes, optional root prompts and folder browsing on the Windows machine and POCO.
- Port transfer execution, cancellation, verification and persisted run history in a later milestone. Use the legacy transfer logic and tests as references.
