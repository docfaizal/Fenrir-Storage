# Fenrir Storage status

## Current

- The Python 0.2.0 transfer engine supports selective TAR and direct ADB transfers, staged non-root restore, per-folder backup archives, checksums and timestamps.
- Transfer validation for **a54fa7b** passed on [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479). Ubuntu ran 10 tests, including isolated simulated ADB round trips. Windows passed six CLI and archive tests and skipped the four POSIX fixtures. [Download the CLI wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479/artifacts/17792704753).
- Physical USB, wireless and rooted-device tests are pending. The [README](README.md) includes an isolated device test.
- The Kotlin app supports native and read-only root browsing, multi-selection, file operations, manual name indexing, metadata and selective media scans. The [Android run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51648977929) for **c5986e7** passed compilation, filesystem unit tests, lint and signature verification. [Download the debug APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51648977929/artifacts/17792977924).

## Next

- Add a folder media audit and photo picker diagnostics with previewed, explicitly confirmed scan requests.
