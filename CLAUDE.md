# CLAUDE.md

Read [AGENTS.md](AGENTS.md) first. Short version:

- Core logic lives in `crates/berth-core`. The Tauri shell lives in `src-tauri`; the React UI lives in `src`.
- Read-only everywhere except `MigrationEngine.execute`, which backs up, writes, and verifies.
- Source stores are never mutated. Claude Code destinations get new transcript files only.
- Migration success comes from `MigrationValidator`, never from process output.
- Do not mention external tools or projects in code, comments or docs.
- Run `cargo test -p berth-core`, `npm test` and `npx tsc --noEmit` before you report work as done.
