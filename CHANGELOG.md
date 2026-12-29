# Changelog

All notable changes to Berth are documented here. Changes for the next release go under
**Unreleased**; `scripts/release.sh X.Y.Z` stamps that section with the version and date.

## Unreleased

## 0.1.0 — 2026-12-29

### New

- Berth 0.1.0: a local-first macOS workbench for AI coding sessions across Claude Code, Codex, OpenCode, ZCode, Antigravity and Cursor.
- **UltraContext is required and on by default.** Berth installs a pinned UltraContext runtime stack and CLI into `~/.berth` on first setup (reusing an existing local runtime when present), starts the Docker/Kiri Compose stack and the real daemon, generates local keys, and verifies the API and MCP endpoint.
- The required `ultracontext` MCP server (HTTP with bearer auth from env, masked everywhere) and built-in `ultracontext` and `switch` skills are auto-projected into every installed harness, adopt existing unmanaged `ultracontext` configs, and are locked against disabling. Other catalog items stay user-managed.
- Sessions are published to UltraContext in the background on bootstrap, every refresh/auto-scan and migration; growing sessions append new messages to their existing contexts.
- If UltraContext is unavailable the full workbench still opens with a persistent required banner (Retry, Restart, log, Settings).
- Compact workbench interface with sidebar navigation, ⌘K switcher, split Sessions workspace with transcript reader, Migration workflow, Projects, Context Files and Settings.
- MCP catalog discovers real configurations from all supported harnesses including project-scoped configs, preserves configuration on import, masks secrets and writes only to installed harnesses with backups/rollback.
- Skills catalog validates symlinks, reports broken links, detects conflicts and migrates unmanaged skills into managed copies with review/bulk migration and adoption backups.
- Built-in migration engine with in-memory preview, verified backup, single-transaction writes, destination-reading verification, history and restore.
- Context Files read-only viewer with secret redaction and overwrite-protected copy.
- Release automation: universal `Berth.app` zip with SHA-256, Homebrew cask generation for the `berth-labs/homebrew-berth` tap, and bundled-app smoke test.

### Changed

- Renamed the Settings/sidebar/startup experience from “Context Index”/“Local index” to UltraContext and updated docs, tests, mock data and third-party notices.
- CI now runs separate test and build jobs, produces a universal app bundle artifact, and runs the smoke test on every push and pull request.
