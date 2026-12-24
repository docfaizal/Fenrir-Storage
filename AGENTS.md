# Fenrir Storage agent instructions

- Read STATUS.md and check recent commits and GitHub Actions before picking up an unfinished task.
- Prioritize performance, battery efficiency, simplicity and data integrity. Avoid overengineering and excessive planning.
- Prefer native APIs and proven system binaries. Minimize external dependencies and keep memory and concurrency bounded.
- Avoid unnecessary background services, polling and wakelocks. Exclude telemetry, analytics and automatic background indexing.
- Benchmark before adding complex optimizations. Record the device, conditions and method alongside measurements. Never fabricate tests or benchmarks.
- Use Kotlin for the Android app and Python for the Windows CLI. Use GitHub Actions for Android compilation and automated tests.
- Keep commits small and focused. Update STATUS.md after meaningful work with the result and next task.
- Keep instructions and build steps portable across Codex, Antigravity, OpenCode and other agents.
- Never upload private files, credentials or sensitive logs. Use synthetic fixtures and keep transferred file contents and metadata out of logs.
- Never perform destructive Android operations without explicit authorization. Keep physical partitions read-only, preserve kernel caches and leave IMS settings unchanged on HyperOS. Treat root as optional.
- Keep file byte content separate from metadata where the platform requires it. Report unsupported or unverified preservation explicitly.
- GitHub is the source of truth. Push completed work and check CI before handing off.
