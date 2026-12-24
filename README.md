# Agent Dev Template

Start an Android app, Python utility, or both from this repository. Use **Use this template** on GitHub, then update the names and next task in STATUS.md.

- **android/** contains a minimal Kotlin app. The **Android APK** workflow builds and lints it on Ubuntu with Gradle 8.13, JDK 17, AGP 8.13.2 and Android SDK 36.
- **desktop/** contains a Python 3.12 CLI with no runtime dependencies. The **Python CLI** workflow tests the installed wheel on Windows and Ubuntu.
- Run either workflow manually from **Actions**. Download the debug APK or Python wheel from the run's **Artifacts** section.
- To try the CLI locally, activate a Python virtual environment, run **python -m pip install ./desktop**, then run **agent-smoke --version**.

## Continue with any coding agent

> Open this GitHub repository and read AGENTS.md and STATUS.md. Inspect recent commits and GitHub Actions results. Continue the next unfinished task in STATUS.md. Implement and test a small, focused change, update STATUS.md with verified results and the next task, then commit and push. Check CI for the pushed commit and record any blockers.
