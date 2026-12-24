# Fenrir Storage status

## Current

- The Python 0.2.0 transfer engine supports selective TAR and direct ADB transfers, staged non-root restore, per-folder backup archives, checksums and timestamps.
- Transfer validation for **a54fa7b** passed on [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479). Ubuntu ran 10 tests, including isolated simulated ADB round trips. Windows passed six CLI and archive tests and skipped the four POSIX fixtures. [Download the CLI wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479/artifacts/17792704753).
- The Kotlin app supports native and read-only root browsing, multi-selection, file operations, manual name indexing and metadata inspection. Its media audit flags images without a visible MediaStore row and .nomedia exclusions. It opens the system picker and cloud settings and previews selected files before rescanning.
- The [Android run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51649403988) for **fad25ce** passed compilation, JVM unit tests, lint and signature verification. The downloaded [debug APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51649403988/artifacts/17793692629) contained the expected package and media audit code.
- Physical USB and wireless transfer benchmarks are recorded below. The native app's root browsing, MediaStore and picker behavior are still awaiting device validation. The [README](README.md) includes an isolated transfer fixture. GitHub retains the artifacts for 30 days.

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
- The released CLI rejected the Windows TAR stream as invalid. On both transports, Windows ADB shell converted LF to CRLF, while adb exec-out preserved raw bytes. The device's adbd ran as root, and the released CLI refused restore under that shell. The temporary harness used exec-out and exec-in for full-archive TAR, and used shell UID 2000 for remote file commands. Direct sync used the existing daemon. These measurements validate the adjusted test path. The released Windows CLI still needs the corresponding fixes.

## Next

- Make the Windows TAR transport binary-safe while preserving remote failure detection. Keep the root restore guard and apply final-path timestamps after content verification. Re-run USB and wireless fixtures through the released CLI, then test Android browsing and media repair with synthetic files.
