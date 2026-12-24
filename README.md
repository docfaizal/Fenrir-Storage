# Fenrir Storage

A lightweight, high-performance, root-aware Android file management, migration, metadata preservation and storage repair toolkit.

The current code is a Kotlin Android smoke app and a Python 3.12 CLI smoke package. See [STATUS.md](STATUS.md) for development progress.

## Intended capabilities

- High-speed selective ADB + TAR streaming over USB or wireless ADB, plus direct uncompressed ADB transfers for ROM Shifter and FrostBackup.
- Optional root, safe backup and restore, and exact file-content preservation along with EXIF, XMP, video metadata and modification timestamps.
- MediaStore diagnostics and selective rescanning, photo picker and cloud media integration troubleshooting, and file ownership, permissions and SELinux diagnostics.
- Fast file browsing and management, with optional indexed search and incremental synchronization planned for later.

The reference setup is a POCO X7 Pro with Dimensity 8400 Ultra, UFS 4.0, USB 2.0 and HyperOS on Android 15 or newer, paired with a Windows 11 laptop. KernelSU root is optional where available.

## Build and try the smoke projects

- Run **Android APK** or **Python CLI** from [GitHub Actions](https://github.com/docfaizal/Fenrir-Storage/actions). The Android job compiles, lints and checks the debug APK signature. Python jobs test the installed wheel on Windows and Ubuntu.
- Download the debug APK or Python wheel from **Artifacts** in a run. Extract the archive before using the artifact.
- In an active Python virtual environment, run **python -m pip install ./desktop** from the repository root, or install the downloaded wheel with pip. Run **fenrir-storage --version** to check the installation.
- Clone or open this same GitHub repository on another computer or smartphone. Read AGENTS.md and STATUS.md before making changes.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
