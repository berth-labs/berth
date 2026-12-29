# Architecture

Berth is a Tauri v2 app: a Rust core, a thin Tauri command layer and a React/TypeScript renderer
styled with shadcn/ui primitives.

```
src/ (React + TypeScript renderer)
   │  typed invoke wrappers in src/lib/api.ts + TanStack Query hooks
   ▼
src-tauri/ (Tauri commands, events, window/menu, AppState)
   │
   ▼
crates/berth-core/ (pure Rust, no Tauri types)
   ├── models.rs / environment.rs / db.rs   models, paths, SQLite index schema (FTS5), preferences
   ├── agents/     claude, opencode, zcode, codex, antigravity:
   │               discovery + scanner + paged parser + destination access/writer
   ├── migration/  engine (plan/execute/verify/restore), validator, backup manager,
   │               process detector, message loader, origin markers, repository
   ├── harness/    MCP catalog (per-harness codecs, backups, import) + Skills catalog/migration
   ├── context/    read-only Context Files discovery, redaction, preview, copy with backup
   └── remote/     UltraContext runtime (network installer, compose, daemon, health) and session ingest
```

## Key components

- **AppState** (`src-tauri/src/state.rs`) owns the host environment (`BERTH_HOME` aware), app paths,
  SQLite database, agent registry, migration catalog, UltraContext runtime and session ingest.
  Bootstrap prepares UltraContext, applies the required default MCP/skill projection to installed harnesses,
  and publishes sessions. Runtime failures never block the workbench; they surface as a persistent
  required banner. Refresh scans agents sequentially, replaces each agent's index in one transaction while
  emitting `index://progress` events, and publishes new/growing sessions to UltraContext.
- **Agent adapters** implement discovery, scanning (incremental `SourceScanState` offsets, read-only
  sources), paged message parsing and optional destination access/writers. Source stores are opened through
  `open_read_only` with a `query_only` fallback for WAL databases without `-shm`.
- **MigrationEngine** plans in memory, refuses stale plans, takes a verified backup, writes in a
  transaction, validates by reading the destination and records history. Restore takes a pre-restore backup
  and refuses while the destination process is running.
- **UltraContext runtime** (`remote/`) downloads a pinned UltraContext stack archive (`flate2` + `tar`) and
  installs a pinned CLI under `~/.berth`, generates local env/keys when absent, runs the Compose stack via
  Docker/Kiri, provisions the API key, verifies `/health` and `/mcp`, and manages the daemon with Node.
  Existing `~/.agents/ultracontext` / `~/.ultracontext` installs are adopted. Every stage is reported as
  health (`install`, `cli`, `engine`, `compose`, `health`, `key`, `mcp`, `daemon`, `ready`); secrets are
  redacted from logs. The process/HTTP ports are injectable for tests.
- **Harness** discovers MCP servers from Claude, Codex (TOML via `toml_edit`), OpenCode (JSON/JSONC with XDG),
  ZCode (`~/.zcode/cli/config.json`), Antigravity (`mcp_config.json` with `httpUrl`) and Cursor, plus
  project-scoped configs for indexed projects. Skills discovery validates symlinks and `SKILL.md`, separates
  dangling links, dedupes shared skills and flags conflicts. Both write only to installed harnesses, back up
  changed files/directories with bounded retention, stage/roll back failures and mask secrets in views.
  The `ultracontext` MCP server (HTTP, bearer auth from env) and the built-in `ultracontext` / `switch` skills
  are required defaults: bootstrap projects only these into installed harnesses, adopts existing
  `ultracontext` configs/variants, and locks them against disabling. Other catalog items remain user-managed.
- **Renderer** has no filesystem or process access. `src/lib/api.ts` wraps Tauri commands, `src/lib/queries.ts`
  holds query keys and mutations, `src/stores/app.ts` holds route/sidebar/selection/theme state, and
  `src/components/app/` holds the compact workbench shell (sidebar, page toolbar, command palette, state views).

## Concurrency

Rust commands that touch SQLite, files or processes run on `spawn_blocking`; the UI thread stays free.
The migration engine and refresh path use mutexes to serialise writes. Progress/status events are emitted
back to the renderer, which invalidates TanStack Query caches on completion.

## Extending another agent

Add an adapter module under `agents/`, implement `AgentAdapter` (and `DestinationWriter` /
`DestinationAccess` when the store can accept copies), register it in `AgentRegistry::standard` and
`MigrationCatalog::standard`, and add the `AgentKind` case and its logo in the renderer.
