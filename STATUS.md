# Fenrir Storage status

## Cloud builds

- See AGENTS.md for the permanent cloud-first policy, build commands and commit-specific download script. Local Windows is for editing and authorized physical-device tests.
- `windows.yml` and `android.yml` replace the previous standalone Python and Android jobs while retaining their essential checks. Windows bundles the existing transfer workspace with the Rust launcher.
- Development artifacts are retained for seven days. The collector stores them under `Artifacts/Windows`, `Artifacts/Android` and `Artifacts/Logs` beneath the directory where it is called.
- Check the Actions runs for the exact pushed SHA before using a build. Release APKs are currently unsigned. On-device testing must be authorized.

## Hosted verification on December 25, 2026

- Windows commit [8575895](https://github.com/docfaizal/Fenrir-Storage/commit/8575895a351238acdbff5a79977ec745cd19cd3d) passed [development](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51737119533) and [optimized release](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51737379960). Rust formatting, Clippy, one Rust test, 21 Python CLI tests on each OS, and the portable package smoke checks passed. The 208 s release job produced the launcher and bundled workspace. SHA-256 matched for all 999 files in the downloaded package.
- Android passed [cold development](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51735967777), [warm development](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736341314) and [optimized release](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576747) with eight JVM tests and lint. The debug APK signature passed verification. The unsigned R8 release APK passed an archive integrity check and its downloaded SHA-256 matched. The release job took 67 s.
- The first Windows attempt was rejected during [workflow parsing](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51735966585). The first Windows [release run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736883445) hit a Cargo argument error. Both were corrected and the affected workflows passed. Gradle 8.13 emits an end-of-support annotation and remains pinned to the verified build combination.

| Development build | Cold build job | Warm build job | Cold → warm dependency resolution | Cold → warm compile and test | Cold → warm cache lookup/restore and save | Cold → warm artifact upload |
| --- | ---: | ---: | --- | --- | --- | --- |
| Windows | 180 s | 109 s | Cargo fetch 11 → 6 s | Clippy 32 → 1 s, Cargo test including compile 40 → 6 s, build/stage 2 → 3 s | Lookup/restore 5 → 21 s, save 23 → 0 s | 3 → 3 s |
| Android | 134 s | 43 s | Gradle resolution 6.51 → 0.33 s, wrapper download 2.8 s cold | Kotlin compile 27.25 → 0.09 s, unit tests 3.58 → 0.02 s from cache | Wrapper validation and lookup/restore 2 → 12 s, save 5 → 0 s | <1 → 2 s |

The Windows comparison used the same commit [cold](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736116733) and [warm](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51736576692). The Android runs used identical Android source and CI configuration across the Windows-only fix. Including supporting jobs, total hosted execution fell from 201 to 135 s for Windows and from 138 to 51 s for Android. The warm runs restored about 209 MiB and 525 MiB respectively. Detailed step times and Gradle profiles are in the downloaded reports.

## Current

- Fenrir 0.3.0 adds a native Windows workspace for selecting phone folders to back up, Windows folders to push, and archives to restore. It shows previews and progress, asks before overwriting and supports cancellation. Open **fenrir-desktop.exe** from the extracted Windows artifact. The bundled **workspace/fenrir-storage.exe** also provides CLI commands.
- Windows uses framed ADB shell streams for binary TAR and checks the remote exit status. Fenrir applies final file timestamps after optional destination SHA-256 verification. The rooted-daemon write guard is on by default. **--as-shell** explicitly requests a verified shell UID 2000 for shared-storage TAR Push and Restore on supported KernelSU devices.
- Synthetic TAR round trips on the POCO passed independent SHA-256 and nanosecond timestamp checks over USB and wireless ADB. A USB Push of two Windows folders also passed SHA-256, timestamps, preview and overwrite protection. Windows and Ubuntu [CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654957038) passed, and the downloaded wheel passed a Windows Tk smoke test with synthetic folders and fake ADB.
- Android 0.3.0 has live filename and path search over a manually refreshed index and marks it potentially stale after app file operations. The media audit distinguishes excluded, missing and unavailable rows, and verified rescans check MediaStore for the selected files after the scan callback. The [Android run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654956788) passed the build, JVM tests, lint and signature check. [Download the debug APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654956788/artifacts/17796690604).
- On-device Android search and media behavior remain to be validated. The [README](README.md) includes an isolated transfer fixture.

## POCO X7 Pro transfer benchmark

December 24, 2026 UTC. Android 15 / HyperOS on the same POCO X7 Pro over USB and paired Wireless debugging at 2.4 GHz. The Windows laptop used ADB Platform Tools 37.0.1 and Fenrir CLI 0.2.0 with the temporary harness adjustments below. Each combination ran two sequential round trips using the same 64.125 MiB of synthetic data across three files in two directories. Rates are payload MiB/s using median end-to-end times. They include archive and restore work and exclude the fixture upload, independent read-back and final timestamp correction.

| Transport | Mode | Backup MiB/s | Restore MiB/s |
| --- | --- | ---: | ---: |
| USB | TAR | 7.65 | 16.70 |
| USB | Direct ADB | 26.65 | 14.98 |
| Wireless | TAR | 2.74 | 4.82 |
| Wireless | Direct ADB | 4.70 | 3.91 |

- All 24 restored file instances matched the original Windows fixture by SHA-256 across the eight measured round trips. Source files and directories stored the requested timestamps to the nanosecond, and the backup manifests matched all five values per trial.
- All 40 restored file and directory timestamps matched immediately after publish. After the first independent SHA-256 read-back, only the 16 directory timestamps still matched. Reapplying file timestamps at their final paths restored all 40 exactly. A second SHA-256 pass verified all 24 files again and left all 40 timestamps unchanged, with a maximum difference of 0 ns.
- The 0.2.0 CLI rejected the Windows TAR stream as invalid. On both transports, Windows ADB shell converted LF to CRLF, while adb exec-out preserved raw bytes. The device's adbd ran as root, and 0.2.0 refused restore under that shell. The benchmark harness used exec-out and exec-in for full-archive TAR, and shell UID 2000 for remote file commands. Direct sync used the existing daemon. The rates in this table apply to that harness.

## Next

- Measure 0.3.0 transfer throughput on the same synthetic benchmark and validate Android search and media repair with isolated synthetic media on the POCO.
