# Fenrir Storage status

## Current

- The Python 0.2.0 transfer engine supports selective TAR and direct ADB transfers, staged non-root restore, per-folder backup archives, checksums and timestamps.
- Transfer validation for **a54fa7b** passed on [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479). Ubuntu ran 10 tests, including isolated simulated ADB round trips. Windows passed six CLI and archive tests and skipped the four POSIX fixtures. [Download the CLI wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479/artifacts/17792704753).
- The Kotlin app supports native and read-only root browsing, multi-selection, file operations, manual name indexing and metadata inspection. Its media audit flags images without a visible MediaStore row and .nomedia exclusions. It opens the system picker and cloud settings and previews selected files before rescanning.
- The [Android run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51649403988) for **fad25ce** passed compilation, JVM unit tests, lint and signature verification. The downloaded [debug APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51649403988/artifacts/17793692629) contained the expected package and media audit code.
- Physical USB, wireless, root, MediaStore and picker behavior remain to be checked on the POCO X7 Pro. The [README](README.md) includes an isolated transfer fixture. GitHub retains the artifacts for 30 days.

## Next

- Run the isolated fixture over USB and wireless ADB on the POCO X7 Pro. Compare TAR and direct throughput, check SHA-256 and timestamp precision, then exercise app browsing, root permission and the media audit against synthetic files.
