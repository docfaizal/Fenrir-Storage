# Fenrir Storage status

## Cloud builds

- See AGENTS.md for the permanent cloud-first policy, build commands and commit-specific download script. Local Windows is for editing and authorized physical-device tests.
- `windows.yml` and `android.yml` replace the previous standalone Python and Android jobs while retaining their essential checks. Windows bundles the existing transfer workspace with the Rust launcher.
- Development artifacts are retained for seven days. The collector stores them under `Artifacts/Windows`, `Artifacts/Android` and `Artifacts/Logs` beneath the directory where it is called.
- Check the Actions runs for the exact pushed SHA before using a build. Release APKs are currently unsigned. On-device testing must be authorized.
## Current

- Fenrir 0.3.0 adds a native Windows workspace for selecting phone folders to back up, Windows folders to push, and archives to restore. It shows previews and progress, asks before overwriting and supports cancellation. Run **fenrir-storage gui** or the installed **fenrir-storage-gui** launcher. [Windows wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654957038/artifacts/17796985700).
- Windows uses framed ADB shell streams for binary TAR and checks the remote exit status. Fenrir applies final file timestamps after optional destination SHA-256 verification. The rooted-daemon write guard is on by default. **--as-shell** explicitly requests a verified shell UID 2000 for shared-storage TAR Push and Restore on supported KernelSU devices.
- Synthetic TAR round trips on the POCO passed independent SHA-256 and nanosecond timestamp checks over USB and wireless ADB. A USB Push of two Windows folders also passed SHA-256, timestamps, preview and overwrite protection. Windows and Ubuntu [CI](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654957038) passed, and the downloaded wheel passed a Windows Tk smoke test with synthetic folders and fake ADB.
- Android 0.3.0 has live filename and path search over a manually refreshed index and marks it potentially stale after app file operations. The media audit distinguishes excluded, missing and unavailable rows, and verified rescans check MediaStore for the selected files after the scan callback. The [Android run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654956788) passed the build, JVM tests, lint and signature check. [Download the debug APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51654956788/artifacts/17796690604).
- On-device Android search and media behavior remain to be validated. The [README](README.md) includes an isolated transfer fixture. GitHub retains the artifacts for 30 days.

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
