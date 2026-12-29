# Project status

Last updated: 2026-12-29.

## Stack

Tauri v2 desktop app. Rust core (`crates/berth-core`), Tauri command/state layer (`src-tauri`),
React 19 + TypeScript + Tailwind v4 + shadcn/ui renderer (`src`). Minimum macOS 26.

## Phases

| Phase | Status | Evidence |
|---|---|---|
| 1 Foundation | Complete | Tauri v2 workspace, Rust core, SQLite index with FTS5, shared design system (compact workbench, warm-paper/indigo tokens), README and docs. |
| 2 Session discovery | Complete | Streaming JSONL with resumable state (Claude Code, Codex incl. zstd rollouts), read-only SQLite stores (OpenCode v2+legacy, ZCode), Antigravity protobuf/transcript readers; FTS5 search; incremental indexing. Rust adapter tests for all five agents. |
| 3 Explorer | Complete | Split sessions workspace with virtualized grouped list, keyboard navigation, filters, transcript reader with markdown, tool steps, metadata popovers, models and outline.
| 4 Migration | Complete | Pair-generic Rust engine: in-memory plan, verified backup, transactional writers, independent destination-reading validator, history, restore; migration and backup tests. |
| 5 Context | Complete | Read-only discovery/preview with secret redaction, overwrite-protected copy with timestamped backup, tests. |
| 6 Harness | Complete | MCP discovery across all harnesses incl. project scopes and real config shapes; per-harness codecs; masked views; unmanaged import preserving config; skills discovery with symlink validation, broken-link reporting, conflict detection, review/bulk migration into managed copies with adoption and backups. 17 Rust harness tests + UI-managed flows. |
| 7 UltraContext | Complete | Required default runtime: pinned network install of stack + CLI under `~/.berth`, env/key generation and reuse, Docker/Kiri Compose, API key provisioning, `/health` + `/mcp` checks, real daemon lifecycle and incremental ingest on bootstrap/refresh/migration. Required `ultracontext` MCP server and built-in skills auto-projected to installed harnesses and locked; full UI stays usable with a persistent required banner and Settings popover (no Stop). |
| 8 Quality | Partial | Rust core test suites and Vitest renderer tests pass (including required defaults and UltraContext banner); bundle smoke test passes. Manual VoiceOver pass, notarization and interrupted-write kill tests remain. |

## Known limits

- Existing copies in destinations are never updated when their source grows.
- Subagents whose parent already exists elsewhere are blocked.
- Duplicate source ids are blocked.
- Broken symlinks in harness skill folders are reported and skipped, never migrated.
- Conflicting unmanaged skills with differing content are not overwritten; they stay unmanaged for manual review.
- Bundles are ad-hoc signed and not notarized.
