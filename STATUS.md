# Fenrir Storage status

## Current

- The Kotlin Android smoke app shows a static screen. The Python 0.2.0 transfer engine supports selective TAR and direct ADB transfers, staged non-root restore, per-folder backup archives, checksums and timestamps.
- Transfer validation for **a54fa7b** passed on [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479). Ubuntu ran 10 tests, including isolated simulated ADB round trips. Windows passed six CLI and archive tests and skipped the four POSIX fixtures. [Download the CLI wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51647546479/artifacts/17792704753).
- Physical USB, wireless and rooted-device tests are pending. The [README](README.md) includes an isolated device test.
- The public project was generated from Agent-Dev-Template. On December 24, 2026, commit 8a157ad passed both push-triggered and manually triggered CI.
- The [Android APK run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613461652) compiled, linted and verified the debug APK signature. The downloaded [APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613172202/artifacts/17778999377) contained the expected application ID.
- The [Python CLI run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613342907) passed two installed-CLI tests each on Windows and Ubuntu. The downloaded [wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613172246/artifacts/17779017852) also installed and passed both tests locally on Windows. Actions artifacts are retained for 30 days.

## Next

- Implement the first native Android file browser, manual index, basic file operations and media metadata inspection.
