# Fenrir Storage agent instructions

- Read [handoff.md](handoff.md) and [STATUS.md](STATUS.md), then check recent commits and GitHub Actions before reusing a component or picking up an unfinished task.
- Prioritize performance, battery efficiency, simplicity and data integrity. Avoid overengineering and excessive planning.
- Prefer native APIs and proven system binaries. Minimize external dependencies and keep memory and concurrency bounded.
- Avoid unnecessary background services, polling and wakelocks. Exclude telemetry, analytics and automatic background indexing.
- Benchmark before adding complex optimizations. Record the device, conditions and method alongside measurements. Never fabricate tests or benchmarks.
- Keep commits small and focused. Update STATUS.md after meaningful work with the result and next task.
- Keep instructions and build steps portable across Codex, Antigravity, OpenCode and other agents.
- Never upload private files, credentials or sensitive logs. Use synthetic fixtures and keep transferred file contents and metadata out of logs.
- Never perform destructive Android operations without explicit authorization. Keep physical partitions read-only, preserve kernel caches and leave IMS settings unchanged on HyperOS. Treat root as optional.
- Keep file byte content separate from metadata where the platform requires it. Report unsupported or unverified preservation explicitly.
- GitHub is the source of truth. Push completed work and check CI before handing off.

## Cloud-first build policy

- This Windows computer is a development terminal and a physical-device test environment. Use standard GitHub-hosted Actions runners for all compilation, dependency resolution, formatting checks, lint and automated tests. Never register this computer as a self-hosted runner.
- Do not install Rustup, a Rust compiler, Cargo, Visual Studio, MSVC Build Tools, additional Windows SDKs, a Java JDK, a Kotlin compiler, Gradle, the Android SDK or NDK, Android Studio, Android emulators, Docker, WSL or any unnecessary toolchain locally. Node.js, Python and any other heavyweight tool require explicit authorization. This does not restrict pinned tools on hosted runners.
- Never silently install software through Winget, Scoop, Chocolatey or any other package manager. Do not uninstall existing software without permission.
- Keep the local setup to Git, GitHub CLI, ADB Platform Tools, coding agents, source code, generated EXEs and APKs, and essential lightweight runtime debugging tools. Physical-device testing is allowed. Obtain authorization before launching a downloaded build or installing an APK on the local device.
- Use pinned action commit SHAs, toolchains and dependency lockfiles. Keep CI tokens read-only where possible and never expose tokens, credentials, signing keys, private files or sensitive ADB logs. Use ordinary hosted runners and trusted caches. Only the default branch and the repository-owned `rebuild` and `rust-rebuild` branches may write Windows build caches. Android retains its existing cache scope.

## Workflows and artifacts

- `windows.yml` on Windows runs the pinned Rust toolchain in `desktop/native` when present. It uses `cargo fetch --locked`, `cargo fmt --all -- --check`, `cargo clippy --locked`, `cargo test --locked` and `cargo build --locked` for `x86_64-pc-windows-msvc`. It runs the simulated ADB and filesystem tests and stages `Fenrir.exe`, licensing notices and build provenance. The workflow builds relevant pushes on `main` and `rust-rebuild`.
- `android.yml` on Ubuntu validates the committed Gradle wrapper and runs `./gradlew --build-cache --no-configuration-cache --profile assembleDebug testDebugUnitTest lintDebug` from `android`. Release mode uses the equivalent Release tasks with R8. An explicit `profile=release` and `sign_release=true` dispatch from `main` or `rust-rebuild` signs the verified release APK in the protected `android-release-signing` environment. Set `source_release_run` to sign the exact optimized APK from an existing successful Android release run. The signed APK records its source SHA and signing run provenance. Always preserve the Fenrir Doctor release certificate across versions. Run emulator tests only when requested or required for a release.
- Default-branch pushes build the affected component. Pull requests use path-aware jobs with stable `Windows validation` and `Android validation` checks. If branch protection is enabled, require those checks and keep the component jobs optional. Builds use development mode by default. Select `profile=release` on manual dispatch or push a `v*` release tag for optimized builds and SHA-256 checksums. Use release artifacts for application benchmarks.
- Commit and push each milestone. Use `gh run list --workflow <file> --commit <full-sha>` to locate runs. Before dispatching, check for a matching run already queued or in progress. New workflows can be validated on push before manual dispatch is available on the default branch. Monitor the exact run with `gh run watch`. Retrieve failed-step logs, fix the issue and rerun only the affected workflow.
- From the current work directory, call `& <repo>/.github/scripts/Get-BuildArtifacts.ps1 -Repository <owner/repo> -Commit <full-sha> -Workflow <file> -RunId <id>`. The script verifies the SHA, watches the run and stores outputs in `Artifacts/Windows`, `Artifacts/Android` and `Artifacts/Logs`, with repository, full SHA, run ID and attempt directories. Use the intended run ID when development and release share a SHA. Keep experimental artifacts for seven days and promote selected stable builds through GitHub Releases.
- Record CI timings from the GitHub job steps and Gradle profile reports. Compare cold and warm runs of the same commit, profile and runner. Include dependency resolution, compilation, tests, cache restore/save, artifact upload and total runner time. Keep caches that provide measurable value. Validate compatibility before enabling Gradle configuration caching or adding more complex build tooling.

## Native desktop milestone

- Fenrir Desktop uses Rust, eframe and the Windows folder dialog. Preserve the single native executable and the read-only startup probes and folder browsing. Keep ADB and filesystem calls off the UI thread.
- The dual-pane transfer controls use the Rust engine under `desktop/native/src/transfer`. Keep root-assisted operations read-only. Restore to Android-managed shared storage with explicit conflict handling and staged verification. Legacy Python transfer code, tests and prior measurements remain on `legacy/python-desktop`.
- Resolve adb.exe through an explicit `FENRIR_ADB`, official Platform Tools beside Fenrir.exe, or PATH. Use explicit device serial arguments. Verify `su -c id` output for UID 0 and recheck read capabilities when a selected transport changes. Latch denied or timed-out root probes for the session. Avoid settings changes and unauthorized device access.
