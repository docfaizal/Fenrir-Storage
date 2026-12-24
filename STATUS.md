# Fenrir Storage status

## Current

- The Kotlin Android smoke app shows a static screen. The Windows CLI package supports help and version. No storage or transfer features are implemented yet.
- The initial GitHub Actions builds and artifact downloads are awaiting validation.

## Next

- After CI validation, implement a read-only **fenrir-storage doctor** command that finds ADB on PATH and reports its version or a clear error. Cover success, missing ADB and subprocess failure with mocked subprocesses on Windows and Linux. Keep the command independent of attached devices.
