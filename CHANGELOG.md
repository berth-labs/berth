# Changelog

Release notes are generated from this file. Changes go under **Unreleased**;
`scripts/release.sh X.Y.Z` stamps that section with the version and date.

## 0.1.0 — 2026-12-29

### New
- Berth 0.1.0: local-first macOS app for browsing, reading and migrating AI coding sessions across Claude Code, OpenCode, ZCode, Codex and Antigravity.
- Compact workbench interface with sidebar navigation, ⌘K switcher, split Sessions workspace with transcript reader, Migration workflow, Projects, Context Files and Settings.
- MCP catalog discovers real configurations from all supported harnesses including project-scoped configs, preserves configuration on import, masks secrets and writes only to installed harnesses with backups/rollback.
- Skills catalog validates symlinks, reports broken links, detects conflicts and migrates unmanaged skills into managed copies with review/bulk migration and adoption backups.
- Built-in migration engine with in-memory preview, verified backup, single-transaction writes, destination-reading verification, history and restore.
- Local Context Index runtime controls and status in the sidebar and Settings.
