# Fenrir Storage status

## Current handoff

- The user reported that Windows transfer speed and the Android app did not meet expectations. Development is paused while they choose components to reuse. [handoff.md](handoff.md) records the reusable source, validation limits, and working-environment requirements.
- The latest optimized Windows reference is `1d6253a`. The [release-mode build](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51834523028) and [development build](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51834523008) each passed 40 tests. They include the Windows ADB TAR transport and restore control-response fixes. The full optimized GUI restore test and physical throughput benchmark remain pending.
- Older local packages, redundant builds and temporary formatting copies were recycled. The latest optimized Windows package and essential logs remain under `Artifacts`. The prior public prereleases and historical commit/run references below remain available as provenance. Older listed local download paths may no longer exist.

## Fenrir Desktop Windows prerelease

- [Fenrir Desktop 0.3.0 for Windows](https://github.com/docfaizal/Fenrir-Storage/releases/tag/fenrir-desktop-v0.3.0) contains the optimized x64 portable build from `a1960701b8bfa56c4131905a77fa2f05e8b95a05`. The ZIP is 2,982,903 bytes and its SHA-256 is `1ff045ef2ded5ef0201b0993bd255029fdab90f989b70e0f9ec6114907319f7a`. Its five files match the [validated Windows artifact](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791227860).
- Windows browsing can be tested with the Android pane disconnected. Live USB and wireless transfers, interrupted-transfer recovery, timestamp checks and throughput measurement remain pending until an authorized phone is available. Android app development is paused following user feedback on usability and feature behavior.

## Fenrir Doctor signed prerelease

- [Fenrir Doctor 0.3.0](https://github.com/docfaizal/Fenrir-Storage/releases/tag/fenrir-doctor-v0.3.0) contains the optimized, release-signed APK for Android 15 and newer. The tag points to source commit `a1960701b8bfa56c4131905a77fa2f05e8b95a05`. The [signing run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51793259156) aligned, signed and verified the exact unsigned APK from the [validated release build](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791227822).
- The signed APK is 2,124,649 bytes. Its SHA-256 `0232c82c57a1675d863d17c5bb9fc62b6e1d9684f64b2222cef7344414a54d07` matches the hosted checksum and the published GitHub asset digest. The downloaded copy is under `Artifacts/Android/Fenrir-Storage/a1960701b8bfa56c4131905a77fa2f05e8b95a05/51793259156-1`.
- Keep the `android-release-signing` environment and its existing key for future updates. The public signing certificate SHA-256 is `99ce390528f786d49efe6154e04d451f9b7e25d956fc5b668cb5ec1f2fa2d222`. Physical-device validation remains pending. Android uses the signer to determine whether an existing installation can be upgraded, so a debug-signed installation requires a separate installation step.

## Transfer engine and Fenrir Doctor

- The native Windows transfer controls support uncompressed TAR and single-file Direct ADB. Backups publish verified snapshots and retain interrupted work with an `.incomplete` suffix. A retry can reuse locally verified checkpoint bytes and checks the Android source before publishing. Manifest-backed restores recover original names from Windows mappings and can resume by skipping matching Android files. Read-only root backup is optional. Restores use Android-managed shared storage.
- Build [a196070](https://github.com/docfaizal/Fenrir-Storage/commit/a1960701b8bfa56c4131905a77fa2f05e8b95a05) passed rustfmt, Clippy, 38 tests and packaging in both Windows profiles. Both Android profiles passed 10 tests, lint and packaging with strict Gradle locking. Development Android signature verification and unsigned release verification passed. Initial Windows runs caught compilation and formatting defects. An early Android Compose build exhausted the Gradle heap during dexing, which passed after increasing the hosted JVM heap to 3 GiB. Both existing workflow files are restored to their prior contents.
- The optimized Windows hosted test measured 4.08 ms, 5.01 ms and 4.99 ms as median times to copy and hash an 8 MiB in-memory fixture at 64 KiB, 256 KiB and 1 MiB buffer sizes. These are fixture measurements. The 95% physical ADB throughput target remains unmeasured.
- Physical-device transfer, connection behavior, Photo Picker, timestamps and scoped repairs remain pending. Follow the isolated test procedure in [README.md](README.md). Direct ADB accepts one regular file, resumed TAR requires Android’s NUL-separated file-list support, and hosted debug APKs use the runner’s debug signing identity. Keep the rebuild branch separate from `main` pending device validation.

### Historical downloaded builds

All four outputs use commit `a1960701b8bfa56c4131905a77fa2f05e8b95a05`. The collector stored them under `Artifacts/Windows/Fenrir-Storage` and `Artifacts/Android/Fenrir-Storage`, followed by the full commit and run ID with `-1` for the first attempt. The parallel `Artifacts/Logs/Fenrir-Storage` directories contain the essential tests and locally verified binary digests. Both release packages also include hosted `SHA256SUMS.txt` files verified against the downloads.

| Build | Hosted run | Binary bytes | Package bytes extracted | Binary SHA-256 |
| --- | --- | ---: | ---: | --- |
| Windows development | [51791197518](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791197518) | 12,804,608 | 13,924,352 | `be4269d55ffa3f06c941a139950fe80501b5bd4b0e54a2f3895825b4d836da73` |
| Windows optimized release | [51791227860](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791227860) | 6,340,096 | 7,460,157 | `82687f0017fcbd7f3df05e2cf8420933688cbb0b3eeacc124e44ba44e74bbc0a` |
| Android debug signed | [51791227818](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791227818) | 25,323,948 | 25,325,103 | `ba05c2325ac3f5944aa0fb2c0b93e8b276bf2cd5b523bba6149d4662897292dd` |
| Android optimized release unsigned | [51791227822](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51791227822) | 2,112,548 | 2,113,812 | `32f6ad463f07564b014d59aedae8a7ec5cf8dedbf6a6c47655c34b601dad6ff5` |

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

- Use the [handoff](handoff.md) when the user selects a component to carry forward. Validate that component with isolated fixtures and equivalent performance conditions before promoting a replacement.
