# Fenrir Storage status

## Current

- The Kotlin Android smoke app shows a static screen. The Windows CLI package supports help and version. No storage or transfer features are implemented yet.
- The public project was generated from Agent-Dev-Template. On December 24, 2026, commit 8a157ad passed both push-triggered and manually triggered CI.
- The [Android APK run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613461652) compiled, linted and verified the debug APK signature. The downloaded [APK](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613172202/artifacts/17778999377) contained the expected application ID.
- The [Python CLI run](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613342907) passed two installed-CLI tests each on Windows and Ubuntu. The downloaded [wheel](https://github.com/docfaizal/Fenrir-Storage/actions/runs/51613172246/artifacts/17779017852) also installed and passed both tests locally on Windows. Actions artifacts are retained for 30 days.

## Next

- Implement a read-only **fenrir-storage doctor** command that finds ADB on PATH and reports its version or a clear error. Cover success, missing ADB and subprocess failure with mocked subprocesses on Windows and Linux. Keep the command independent of attached devices.
