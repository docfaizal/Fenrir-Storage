# Agent instructions

- Read STATUS.md and check recent commits and GitHub Actions before picking up an unfinished task.
- Prefer simple native APIs, proven tools and minimal dependencies. Keep memory and concurrency bounded.
- Use GitHub Actions for Android builds and automated tests. Report tests and benchmarks from actual runs.
- Keep commits small and focused. Update STATUS.md after meaningful work with the result and next task.
- Keep instructions and build steps portable across Codex, Antigravity, OpenCode and other agents.
- Keep private data, credentials and sensitive logs out of commits and CI. Ask for explicit authorization before destructive device actions.
- GitHub is the source of truth. Push completed work and check CI before handing off.
