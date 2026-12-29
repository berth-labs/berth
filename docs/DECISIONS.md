# Decisions

Each entry is dated. A reversal is a new entry that refers to the old one.

## D-01 · Tauri v2, Rust core, React/TypeScript renderer (2026-12-29)
Berth is a Tauri v2 desktop app: a pure Rust core crate (`crates/berth-core`), a thin Tauri command/state
layer (`src-tauri`), and a React 19 + TypeScript renderer styled with Tailwind v4 and customized shadcn/ui
primitives (`src`). Minimum macOS 26. The renderer has no filesystem or process access; it uses typed Tauri
commands. Bundles are built by Tauri as an app/zip with SHA-256.

## D-02 · Core layering and boundaries (2026-12-29)
The core is a pure Rust library with no Tauri types. Agent adapters own discovery, scanning, paged parsing
and optional destination access/writers. Migration, harness catalogs, context files and the local Context
Index runtime are separate modules with small public surfaces. Features depend on the core, never on agent
storage details.

## D-03 · Read-only sources, streamed and paged (2026-12-29)
Source stores are never mutated. Inspection and planning open read-only SQLite connections, falling back to
read-write with `PRAGMA query_only = ON` when a WAL database has no `-shm`. JSONL transcripts are streamed
one complete line at a time with resumable byte offsets; full conversations are never stored in the index
and are paged from the source when opened.

## D-04 · Local SQLite index with FTS5 (2026-12-29)
The app index lives at `~/Library/Application Support/Berth/berth.sqlite` (or under `BERTH_HOME`) and stores
metadata, a capped search excerpt and migration history. Search uses SQLite FTS5. Preferences are one JSON
document in the database; only UI state lives in localStorage.

## D-05 · Migration is built in and verified by reading the destination (2026-12-29)
Migration is pair-generic between Claude Code, OpenCode, ZCode, Codex and Antigravity. Planning never
writes; it builds rows in memory, computes a destination signature and source fingerprints. Execution
refuses stale plans, takes a verified online backup first, writes in a single transaction and records the
job. `MigrationValidator` decides success by reading the destination, never from process output. Existing
copies are detected by the `berth_origin` marker and never rewritten. Subagents and required parents are
included explicitly; duplicate source ids and same-agent pairs are blocked.

## D-06 · Write policy and restore (2026-12-29)
Sources are never mutated. Claude Code as a destination creates new transcript files; existing transcripts
are never opened for writing. Restore is refused while the destination agent is running and always takes a
pre-restore backup.

## D-07 · Context Files and secret redaction (2026-12-29)
`CLAUDE.md`, `AGENTS.md`, memory, rule and configuration files are discovered read-only. Settings and
configuration previews show keys and value types only; values are never displayed because they can contain
credentials. Copies are explicit and overwrite-protected, keeping a timestamped backup of the previous file.

## D-08 · Harness writes are explicit, installed-only and reversible (2026-12-29)
MCP and skill writes touch only harnesses detected as installed, back up changed files/directories with
collision-safe names and bounded retention, stage/roll back failures, and mask secrets in every view.
MCP discovery covers Claude Code, Codex (TOML via `toml_edit`), OpenCode (JSON/JSONC, XDG), ZCode
(`cli/config.json`), Antigravity (`mcp_config.json`, `httpUrl`) and Cursor, plus project-scoped configs for
indexed projects. Import preserves command/args/env/url/headers and per-harness variants.
Skills discovery validates symlinks and `SKILL.md`, scans Antigravity `~/.gemini/config/skills`, Cursor
`skills` + `skills-cursor` and shared `~/.agents/skills`, reports dangling links separately, dedupes shared
copies and flags conflicts. Unmanaged skills migrate by review-then-bulk-migrate into `~/.berth/skills`,
adopting matching harness copies with sidecars/backups and never overwriting conflicts.

## D-09 · Local Context Index requirement (2026-12-29)
Superseded by D-13. The runtime process/HTTP layer and session ingest live in the remote module with
injectable process/HTTP ports for tests; secrets stay in files and are redacted from logs.

## D-10 · Brand and interface system (2026-12-29)
Warm-paper surfaces in light mode and graphite in dark mode, with indigo from the app icon carrying structure,
primary actions, selection, links and focus rings; coral stays on the brand mark and live accents only.
The workbench layout uses a compact sidebar, 44px page toolbars, dense rows, split panes and native-style
controls. Motion is limited to hover, press, disclosure, toast and migration result timings; route and list
changes do not animate, and Reduce Motion collapses movement to a fade. Minimum macOS 26.

## D-11 · Fresh Berth identity (2026-12-29)
Berth starts with a clean identity: bundle identifier `app.berth.desktop`, data at
`~/Library/Application Support/Berth`, runtime and skills under `~/.berth`, environment override `BERTH_HOME`,
localStorage prefix `berth.`, and the `berth_origin` / `.berth-version` markers. There is no automatic import
from other app identities.

## D-12 · Testing (2026-12-29)
Core behaviour is covered by Rust tests (`cargo test -p berth-core`): adapters, migration engine/backup/
validation, harness discovery/codecs/migration, context redaction/copy, and the UltraContext runtime with
fake process/HTTP ports. Pure renderer helpers and the Sessions turn builder/workspace are covered by Vitest
(`npm test`). Bundled-app smoke tests run on an isolated demo home.

## D-13 · UltraContext is the required default; migration stays for native moves (2026-12-29)
Berth treats UltraContext as a required, always-on shared context layer so switching harnesses no longer
requires manually moving context or skills. On first setup Berth downloads a pinned UltraContext stack
archive and CLI into `~/.berth` (reusing an existing local runtime/env when present), generates local
secrets when absent, starts the Docker/Kiri Compose stack, provisions the API key, verifies `/health` and
`/mcp`, and manages the real UltraContext daemon. Normal launches show the full UI with a persistent required
banner when any stage fails; isolated `BERTH_HOME` test/demo runs skip the runtime.
The required `ultracontext` MCP server (HTTP URL + bearer auth from env, masked in every view) and the
built-in `ultracontext` and `switch` skills replace `context-index` and are auto-projected only into
installed harnesses, with backups, adoption of existing unmanaged `ultracontext` configs, and locked
toggles. Other catalog items remain user-managed. Sessions are published on bootstrap, every refresh or
auto-scan, and migrations; growing sessions append new messages to their existing UltraContext context.
No Stop control is exposed. Native Migration remains available when a session itself should move into
another agent.
