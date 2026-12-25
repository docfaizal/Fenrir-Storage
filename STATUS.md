# Fenrir Storage status

## Transfer engine and Fenrir Doctor

- The native Windows transfer controls support uncompressed TAR and single-file Direct ADB. Backups publish verified snapshots and retain interrupted work with an `.incomplete` suffix. Manifest-backed restores recover original names from Windows mappings and can resume by skipping matching Android files. Read-only root backup is optional. Restores use Android-managed shared storage.
- The [Fenrir Doctor debug build](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51788992960) passed hosted unit tests, lint, build and debug signature verification. It introduces the AMOLED Compose diagnostics screen, scoped MediaStore checks, scanner callback verification, manifest and timestamp checks, optional read-only root inspection and reversible selected-item changes. The original Compose dependency trial exhausted the hosted Gradle heap during dexing. A 3 GiB heap resolved that failure.
- [Windows run 51788943692](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51788943692) passed Clippy, tests and packaging on the hosted formatted source. The formatting gate rejected that run because the alignment was not committed. Later validation is required for the additional metadata and safety changes.
- Physical-device transfer, Photo Picker and timing measurements remain pending. Follow the isolated test procedure in [README.md](README.md). Keep the rebuild branch separate from `main` pending that validation.

## Dual-pane Windows refinement

- Android and Windows now stay visible side by side with independent scrolling. Both trees support lazy expansion, session caching, breadcrumb and keyboard navigation, and separate recursive selections with mixed parent checkboxes. Windows can browse drives, show available space and open the native folder picker. History and Settings are in the toolbar. Backup and Restore remain disabled pending transfer execution.
- The device toolbar shows authorization, Android version, verified root and the transport reported by ADB. The details popover retains the raw model and serial and shows storage and TAR capabilities. Known POCO X7 Pro model identifiers are mapped to the friendly name. Unverified transports remain Unknown. Android folder timings are available in History after enumeration.
- Build [7c9e2aa](https://github.com/docfaizal/Fenrir-Storage/commit/7c9e2aa4b7e1fcb107d1d41be5a4a4c9a61492c9) passed [Windows development CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51785142106), including rustfmt, Clippy, 25 tests, the x64 build and portable packaging. Earlier validation caught compilation and formatting issues. The final run passed the independent-scroll and scripted divider-drag tests.
- The verified download is under `Artifacts/Windows/Fenrir-Storage/7c9e2aa4b7e1fcb107d1d41be5a4a4c9a61492c9/51785142106-1`. The four-file artifact is 4,293,586 bytes compressed and 12,625,424 bytes extracted. `Fenrir.exe` is 11,602,944 bytes with SHA-256 `c15e1bbea15878a953273a203ae3aedcf4fd730fc7f11ee20a1b3f69e1f3810f`.
- The final executable was checked on Windows with ADB disabled using a synthetic folder tree. The native picker, folder expansion, mixed parent selection and maximize reflow were observed. The screenshot `Fenrir-dual-pane-maximized.jpg` is in the matching `Artifacts/Logs` run directory. Desktop input automation could not verify a live divider drag. Hands-on divider and connected-device checks remain pending.
- The [hosted Windows browsing fixture](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51748958585) measured 3.4126 ms for the first listing and projection of 250 synthetic entries, and 5.4 µs for cached projection. These measurements cover the Windows browsing code. Android enumeration and end-to-end interaction on a physical device still need measurement.

## Native desktop rebuild

- `rust-rebuild` replaces the Rust launcher and Python workspace with a single Fenrir.exe. The prior source, tests, build results and POCO transfer measurements are preserved on [legacy/python-desktop](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop).
- The first native milestone introduced authorized device browsing, capability checks, explicit folder measurement, Windows backup browsing and legacy history. It used separate Backup and Restore views at the time.
- Backup and Restore transfer actions are disabled. Legacy archives can be selected as units. Individual archive contents and SHA-256 verification are deferred.
- The previous optimized package contained 1,000 files on disk, including its checksum manifest, totaling 32,366,462 bytes unpacked and 14,003,987 bytes as a GitHub artifact. Its Tcl and Tk data directories contributed 921 files. The rebuild distributes the native executable, licenses and build provenance. It uses an existing official ADB installation or recognizes Platform Tools placed beside the application.
- Windows CI uses the existing hosted workflow, pinned Rust lockfile, path routing, development and release profiles, and commit-specific artifact collection. The artifact's file inventory is uploaded in the Windows test reports.

## First native Windows artifact

- Build commit [40d475f](https://github.com/docfaizal/Fenrir-Storage/commit/40d475f45d41cfe83ff5e7ea816336c8e0cd333e) passed [Windows development CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51742107386). The hosted job passed rustfmt, Clippy, all 16 tests, the native build and portable packaging. The simulated cases cover device states, multiple transports, reconnect, root authorization and timeouts, loss of transport during a root check, binary folder response framing and folder browsing.
- The downloaded artifact matched the build commit and CI file inventory. It contains four files totaling 11,730,960 bytes unpacked. The downloaded GitHub artifact was 4,019,402 bytes compressed. Fenrir.exe is 10,708,480 bytes. Its PE header identifies an x64 Windows GUI application, and its import table contains only Windows system DLLs.
- Fenrir.exe SHA-256 is `760c4e6e95e32a4b936b681a29f8c1f353a1aefc1a662be34baa2dc3d75c5688`. The artifact collector stored the exact run under `Artifacts/Windows/Fenrir-Storage/40d475f45d41cfe83ff5e7ea816336c8e0cd333e/51742107386-1`. The matching `Artifacts/Logs` directory contains the test report and portable file inventory.
- The [first implementation run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51741259354) failed Clippy on a redundant catalog branch. The correction passed hosted validation. The user later confirmed ADB authorization, UID 0, shared and root storage access, and native TAR on the first native version.

## Android

- The Android implementation and CI remain on the existing code. The last [debug validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736341314) and [R8 release validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576747) passed eight unit tests and lint. The release APK is unsigned.
- On-device Android search and media behavior still need authorization and verification with isolated test data.

## Next

- Follow the [Windows and physical-device checks](README.md). With the phone disconnected, drag the divider in both directions and scroll each pane separately. With an authorized device connected, verify the friendly name and raw model, compare transport against the actual connection, open and reopen a small test folder, and confirm listings refresh after reconnect. Use the History listing timings to compare the first and cached expansion.
- Validate the new transfer and diagnostic paths on authorized isolated fixtures before considering a merge. Backup recovery reuses verified checkpoint files for the same selected paths and creates a fresh snapshot. Restore recovery retains matching files already published on Android.
