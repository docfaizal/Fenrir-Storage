# Fenrir Storage status

## Transfer engine and Fenrir Doctor

- The native Windows transfer controls support uncompressed TAR and single-file Direct ADB. Backups publish verified snapshots and retain interrupted work with an `.incomplete` suffix. A retry can reuse locally verified checkpoint bytes and checks the Android source before publishing. Manifest-backed restores recover original names from Windows mappings and can resume by skipping matching Android files. Read-only root backup is optional. Restores use Android-managed shared storage.
- Android build [b0aa659](https://github.com/docfaizal/Fenrir-Storage/commit/b0aa65923e9a1fec01ee75754d67c73d0ed1753a) passed 10 hosted tests, lint and packaging in both [signed debug](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51790490097) and [unsigned R8 release](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51790493669) modes with strict Gradle locking. The initial Compose dependency trial exhausted the hosted Gradle heap during dexing. A 3 GiB heap resolved the failure.
- The exact APKs were downloaded under `Artifacts/Android/Fenrir-Storage/b0aa65923e9a1fec01ee75754d67c73d0ed1753a` in run directories `51790490097-1` and `51790493669-1`. The debug APK is 25,323,948 bytes (`60a15afede0c92e299a1cc53c8c058b850d168676699823532a95174f8930830`). The unsigned release APK is 2,112,548 bytes (`91aeb148e7386c26e9a231a0e10d81a51795e746bcf0170f6f99064c18b1f405`). The release digest matches its hosted checksum. Hosted debug signing uses the runner’s debug identity.
- [Windows run 51788943692](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51788943692) passed Clippy, tests and packaging on the hosted formatted source. The formatting gate rejected that run because the alignment was not committed. Later validation is required for the additional metadata and safety changes.
- Physical-device transfer, Photo Picker and timing measurements remain pending. Follow the isolated test procedure in [README.md](README.md). Keep the rebuild branch separate from `main` pending that validation.

## Dual-pane Windows refinement

- Android and Windows stay visible side by side with independent scrolling. Both trees support lazy expansion, session caching, breadcrumb and keyboard navigation, and separate recursive selections with mixed parent checkboxes. Windows can browse drives, show available space and open the native folder picker. History and Settings are in the toolbar. The original browsing build shipped with transfer controls disabled.
- The device toolbar shows authorization, Android version, verified root and the transport reported by ADB. The details popover retains the raw model and serial and shows storage and TAR capabilities. Known POCO X7 Pro model identifiers are mapped to the friendly name. Unverified transports remain Unknown. Android folder timings are available in History after enumeration.
- Build [7c9e2aa](https://github.com/docfaizal/Fenrir-Storage/commit/7c9e2aa4b7e1fcb107d1d41be5a4a4c9a61492c9) passed [Windows development CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51785142106), including rustfmt, Clippy, 25 tests, the x64 build and portable packaging. Earlier validation caught compilation and formatting issues. The final run passed the independent-scroll and scripted divider-drag tests.
- The verified download is under `Artifacts/Windows/Fenrir-Storage/7c9e2aa4b7e1fcb107d1d41be5a4a4c9a61492c9/51785142106-1`. The four-file artifact is 4,293,586 bytes compressed and 12,625,424 bytes extracted. `Fenrir.exe` is 11,602,944 bytes with SHA-256 `c15e1bbea15878a953273a203ae3aedcf4fd730fc7f11ee20a1b3f69e1f3810f`.
- The final executable was checked on Windows with ADB disabled using a synthetic folder tree. The native picker, folder expansion, mixed parent selection and maximize reflow were observed. The screenshot `Fenrir-dual-pane-maximized.jpg` is in the matching `Artifacts/Logs` run directory. Desktop input automation could not verify a live divider drag. Hands-on divider and connected-device checks remain pending.
- The [hosted Windows browsing fixture](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51748958585) measured 3.4126 ms for the first listing and projection of 250 synthetic entries, and 5.4 µs for cached projection. These measurements cover the Windows browsing code. Android enumeration and end-to-end interaction on a physical device still need measurement.

## Native desktop rebuild

- `rust-rebuild` replaces the Rust launcher and Python workspace with a single Fenrir.exe. The prior source, tests, build results and POCO transfer measurements are preserved on [legacy/python-desktop](https://github.com/docfaizal/Fenrir-Storage/tree/legacy/python-desktop).
- The first native milestone introduced authorized device browsing, capability checks, explicit folder measurement, Windows backup browsing and legacy history. It used separate Backup and Restore views at the time.
- The first native build scoped backup and restore to browsing. Legacy archives could be selected as units and inspected through History.
- The previous optimized package contained 1,000 files on disk, including its checksum manifest, totaling 32,366,462 bytes unpacked and 14,003,987 bytes as a GitHub artifact. Its Tcl and Tk data directories contributed 921 files. The rebuild distributes the native executable, licenses and build provenance. It uses an existing official ADB installation or recognizes Platform Tools placed beside the application.
- Windows CI uses the existing hosted workflow, pinned Rust lockfile, path routing, development and release profiles, and commit-specific artifact collection. The artifact's file inventory is uploaded in the Windows test reports.

## First native Windows artifact

- Build commit [40d475f](https://github.com/docfaizal/Fenrir-Storage/commit/40d475f45d41cfe83ff5e7ea816336c8e0cd333e) passed [Windows development CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51742107386). The hosted job passed rustfmt, Clippy, all 16 tests, the native build and portable packaging. The simulated cases cover device states, multiple transports, reconnect, root authorization and timeouts, loss of transport during a root check, binary folder response framing and folder browsing.
- The downloaded artifact matched the build commit and CI file inventory. It contains four files totaling 11,730,960 bytes unpacked. The downloaded GitHub artifact was 4,019,402 bytes compressed. Fenrir.exe is 10,708,480 bytes. Its PE header identifies an x64 Windows GUI application, and its import table contains only Windows system DLLs.
- Fenrir.exe SHA-256 is `760c4e6e95e32a4b936b681a29f8c1f353a1aefc1a662be34baa2dc3d75c5688`. The artifact collector stored the exact run under `Artifacts/Windows/Fenrir-Storage/40d475f45d41cfe83ff5e7ea816336c8e0cd333e/51742107386-1`. The matching `Artifacts/Logs` directory contains the test report and portable file inventory.
- The [first implementation run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51741259354) failed Clippy on a redundant catalog branch. The correction passed hosted validation. The user later confirmed ADB authorization, UID 0, shared and root storage access, and native TAR on the first native version.

## Android

- The previous Android file-browser milestone passed its [debug validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736341314) and [R8 release validation](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576747) with eight unit tests and lint. Current Fenrir Doctor results are above.

## Next

- Follow the [Windows and physical-device checks](README.md). With the phone disconnected, drag the divider in both directions and scroll each pane separately. With an authorized device connected, verify the friendly name and raw model, compare transport against the actual connection, open and reopen a small test folder, and confirm listings refresh after reconnect. Use the History listing timings to compare the first and cached expansion.
- Validate the new transfer and diagnostic paths on authorized isolated fixtures before considering a merge. Backup recovery reuses verified checkpoint files for the same selected paths and creates a fresh snapshot. Restore recovery retains matching files already published on Android.
