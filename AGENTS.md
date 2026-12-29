# AGENTS.md — Berth

Guidance for coding agents working in this repository.

## What this is
Berth is a local-first macOS app built with Tauri v2, React/TypeScript and a Rust core (macOS 26+). It
indexes Claude Code, OpenCode, ZCode, Codex and Antigravity sessions, inspects them read-only, manages MCP
servers and skills across harnesses, and migrates sessions between agents with built-in writers. The app
requires UltraContext at `~/.berth/` by default (auto-installed and wired into installed harnesses; full UI
stays available with a required banner if it is down).

## Layout
- `crates/berth-core/`: pure Rust core, no Tauri types. `models.rs`, `db.rs`, `environment.rs`, `agents/` (per-agent discovery, parsing and writers), `migration/` (plan, engine, writers, backup, validation), `context/`, `remote/` (UltraContext runtime, network installer, daemon and ingest), `harness/` (MCP and Skills catalogs).
- `src-tauri/`: Tauri shell: window/menu setup, state, commands, event emission.
- `src/`: React renderer. `components/ui/` are shadcn primitives, `components/app/` is the workbench shell (sidebar, toolbar, command palette, state views), `features/<feature>/` holds each screen, `lib/` holds types, API wrappers, query hooks and formatting, `stores/app.ts` holds UI state.
- `src/styles/globals.css`: design tokens and theme.
- `docs/`: keep current. `design/logo/AppIcon.icon`: icon source; `src-tauri/icons/` holds generated icons.

## Rules
1. Source stores are never mutated. Writes happen only in `MigrationEngine.execute`, after a verified backup. Claude Code as a destination creates new transcript files; existing transcripts are never opened for writing.
2. Inspection and planning use read-only connections (`open_read_only` / `query_only`). Do not add DDL or write pragmas to those paths.
3. Migration success is decided by `MigrationValidator`, which reads the destination. Never decide it from process output.
4. Do not name external tools or projects in code, comments, docs or UI, except UltraContext, which is a required first-class default and is documented in `THIRD_PARTY_NOTICES.md`.
5. Settings and configuration files are shown as key and type outlines only. Their values can be credentials. MCP configurations are masked in every view.
6. Keep React views small. Business logic belongs in the Rust core or view-model/query helpers. Renderer code never gets direct filesystem or process access; go through typed Tauri commands.
7. Rust: no `unwrap()` on fallible runtime data where an error can be returned; TypeScript strict mode must pass. No force unwraps in Rust/TS.
8. Run `cargo test -p berth-core`, `npm test` and `npx tsc --noEmit` before reporting work as done.

## Commands
- Dev app: `npm install && npm run tauri dev`
- Frontend build: `npm run build`
- Renderer tests: `npm test`
- Core tests: `cargo test -p berth-core`
- App bundle: `scripts/make-app-bundle.sh` → `build/Berth.app` (universal when both Rust targets are installed), zip and checksum
- Smoke test of the bundle on invented data: `scripts/smoke-test.sh`. Demo home: `scripts/demo-data.sh DIR`, then `BERTH_HOME=DIR`. Worst-case: `scripts/demo-data-worst-case.sh DIR [--bulk N]`.
- Release: see `docs/RELEASING.md`. Never push or tag without the user's explicit go-ahead.
