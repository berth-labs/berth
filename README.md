# Berth

![Berth sessions workspace showing the session list beside a read-only transcript](docs/assets/sessions.png)

**Berth** is a local-first macOS app for AI coding sessions. It finds your Claude Code, OpenCode, ZCode,
Codex and Antigravity sessions, lets you browse and search them, manages MCP servers and skills across
harnesses, and moves sessions between those agents safely.

It is local-first. It has no account, no telemetry, and no network dependency. It reads your files and
databases on your Mac and writes only when you confirm a migration or a catalog change.

Built with Tauri v2 and a Rust core; the interface is React + TypeScript with shadcn/ui components and a
dense, compact desktop layout.

## Features

- **Discovery.** Finds Claude Code (`~/.claude/projects`), OpenCode (`opencode.db`), ZCode
  (`~/.zcode/cli/db/db.sqlite`), Codex (`~/.codex`) and Antigravity conversations, including custom
  locations set in Settings.
- **Explorer.** A split sessions workspace with search, agent/sort/subagent filters, project or date
  grouping, keyboard navigation, and a read-only transcript reader with markdown, tool steps, metadata
  and an outline inspector.
- **Migration.** Choose a source and a destination, select sessions, preview exactly what will be written,
  back up the destination, write, then verify the result by reading the destination. Existing copies are
  detected and left alone.
- **Verification.** Checks copies that already exist, read-only, including whether OpenCode's own API lists them.
- **MCP catalog.** Discovers user and project MCP servers from all supported harnesses (JSON, JSONC and TOML),
  shows every server with masked configuration and per-harness variants, and imports unmanaged servers with
  their real configuration intact. Changes are written only to installed harnesses, with backups and rollback.
- **Skills catalog.** Finds user and shared skills across harnesses, validates symlinks, separates broken
  links, flags conflicting copies, and migrates unmanaged skills into managed copies (review and bulk migrate)
  with adoption of matching harness copies and backups.
- **Context Files.** Read-only view of `CLAUDE.md`, `AGENTS.md`, memory, rule and configuration files;
  settings values are never shown. Copies happen only on request, with overwrite protection and a backup.
- **Local Index.** The sidebar and Settings show Context Index health and let you start, stop, restart or
  reindex it.

## Requirements

- macOS 26 or later
- Node.js 22 or later
- Rust 1.85 or later (stable; Tauri v2 toolchain)
- Any of Claude Code, OpenCode, ZCode, Codex or Antigravity, if you want to index their sessions
- Docker or the local Context Index runtime (skipped for isolated `BERTH_HOME` runs)

Berth does not need any other tool installed.

## Build from source

```sh
npm install
npm run tauri build
scripts/make-app-bundle.sh   # app bundle, zip and checksum in build/
```

For a quick demo without your own sessions:

```sh
scripts/demo-data.sh /tmp/berth-demo
BERTH_HOME=/tmp/berth-demo build/Berth.app/Contents/MacOS/berth
```

`scripts/demo-data-worst-case.sh DIR` generates layout-stress data; see [Development](docs/DEVELOPMENT.md).

## Install

With [Homebrew](https://brew.sh), using this repository as the tap:

```sh
brew tap ridvanaltun/berth https://github.com/ridvanaltun/Berth
brew install --cask ridvanaltun/berth/berth
```

Or download `Berth-<version>.zip` from [Releases](https://github.com/ridvanaltun/Berth/releases),
unzip it, and move **Berth.app** to `/Applications`.

Builds are ad-hoc signed and not yet notarized by Apple, so macOS blocks the first launch. Open
**System Settings → Privacy & Security**, click **Open Anyway** once, or run
`xattr -dr com.apple.quarantine /Applications/Berth.app`.

## How migration stays safe

1. **Preview writes nothing.** The plan is computed in memory from the transcripts and the destination.
2. **Stale plans are refused.** If the database or a transcript changed after planning, you plan again.
3. **Backup first.** A consistent copy is made with SQLite's online-backup API and checked before any write.
4. **One transaction.** All rows are written together. A failure rolls everything back.
5. **Verification reads the database.** Success is decided by independent checks, not by the process.
6. **Originals are untouched.** Source files are checksummed before and after.

## Project layout

```
crates/berth-core/  Rust core: agents, index database, migration, context, harness, Context Index runtime
src-tauri/          Tauri shell: window, commands, events, state
src/                React renderer: workbench shell, shadcn/ui components, feature screens
src-tauri/icons/    App icons generated from design/logo
scripts/            demo data, worst-case fixture, bundle, smoke test
docs/               architecture, data model, migration, development, decisions, status
```

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Data model](docs/DATA_MODEL.md)
- [Migration](docs/MIGRATION.md)
- [Development](docs/DEVELOPMENT.md)
- [Releasing](docs/RELEASING.md)
- [Decisions](docs/DECISIONS.md)
- [Project status](docs/PROJECT_STATUS.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)

## Licence

MIT. See [LICENSE](LICENSE).
