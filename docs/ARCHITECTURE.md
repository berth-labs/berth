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
   └── remote/     Context Index runtime (process/HTTP) and session ingest/publish
```

## Key components

- **AppState** (`src-tauri/src/state.rs`) owns the host environment (`BERTH_HOME` aware), app paths,
  SQLite database, agent registry, migration catalog, Context Index runtime and session ingest.
  Bootstrap ensures the local index is ready; refresh scans agents sequentially and replaces each agent's
  index in one transaction while emitting `index://progress` events.
- **Agent adapters** implement discovery, scanning (incremental `SourceScanState` offsets, read-only
  sources), paged message parsing and optional destination access/writers. Source stores are opened through
  `open_read_only` with a `query_only` fallback for WAL databases without `-shm`.
- **MigrationEngine** plans in memory, refuses stale plans, takes a verified backup, writes in a
  transaction, validates by reading the destination and records history. Restore takes a pre-restore backup
  and refuses while the destination process is running.
- **Harness** discovers MCP servers from Claude, Codex (TOML via `toml_edit`), OpenCode (JSON/JSONC with XDG),
  ZCode (`~/.zcode/cli/config.json`), Antigravity (`mcp_config.json` with `httpUrl`) and Cursor, plus
  project-scoped configs for indexed projects. Skills discovery validates symlinks and `SKILL.md`, separates
  dangling links, dedupes shared skills and flags conflicts. Both write only to installed harnesses, back up
  changed files/directories with bounded retention, stage/roll back failures and mask secrets in views.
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
