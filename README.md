<div align="center">

<img src="docs/assets/icon.png" width="112" height="112" alt="Berth app icon" />

# Berth

### One context. Every harness.

**Browse, migrate and share AI coding sessions, MCP servers and skills across Claude Code, Codex, OpenCode, ZCode, Antigravity and Cursor — without hand-editing config files or moving context around.**

[![CI](https://github.com/berth-labs/berth/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/berth-labs/berth/actions/workflows/ci.yml)
[![Version](https://img.shields.io/github/v/release/berth-labs/berth?color=blue&label=version)](https://github.com/berth-labs/berth/releases)
[![Platform](https://img.shields.io/badge/platform-macOS%2026%2B-lightgrey.svg)](https://github.com/berth-labs/berth/releases)
[![Built with Tauri](https://img.shields.io/badge/built%20with-Tauri%202-orange.svg)](https://tauri.app/)
[![Rust core](https://img.shields.io/badge/core-Rust-dea584.svg?logo=rust&logoColor=white)](crates/berth-core)
[![Homebrew](https://img.shields.io/badge/Homebrew-berth--labs%2Fberth-FBB040.svg?logo=homebrew&logoColor=white)](https://github.com/berth-labs/homebrew-berth)
[![License](https://img.shields.io/github/license/berth-labs/berth?color=green)](LICENSE)
[![Downloads](https://img.shields.io/github/downloads/berth-labs/berth/total)](https://github.com/berth-labs/berth/releases)

English | [Changelog](CHANGELOG.md) | [Architecture](docs/ARCHITECTURE.md) | [Development](docs/DEVELOPMENT.md)

**[Install](#install) · [Quick Start](#quick-start) · [Features](#features) · [UltraContext](#ultracontext-by-default) · [FAQ](#faq) · [Contributing](#contributing)**

</div>

<p align="center">
  <img src="docs/assets/sessions.png" alt="Berth sessions workspace showing the session list, transcript reader and UltraContext status" width="100%" />
</p>

## Why Berth

Every coding harness keeps its own session history. Switching tools usually means losing context, copying transcripts by hand, re-creating MCP servers and reinstalling the same skills over and over.

Berth gives you two ways to work instead:

| Workflow | What it does |
| --- | --- |
| **Stay in your harness** — default | Berth installs and runs **UltraContext**, wire its MCP server and required skills into every detected harness, and keeps sessions published in the background. Switch agents whenever you like; your context is already there. |
| **Move a session natively** — Migration | When you want an actual copy inside another agent, pick a source and destination, preview what will be written, back up the destination, migrate in one transaction and verify by reading the destination. |

Everything is local-first: no account, no telemetry, and your source session stores are never mutated. Berth only writes when you confirm a migration, catalog change or UltraContext setup, and backs up changed harness files first.

## Features

### 🔗 UltraContext by default

- **Required and automatic.** Berth installs a pinned UltraContext runtime stack and CLI under `~/.berth` on first setup (reusing an existing `~/.agents/ultracontext` / `~/.ultracontext` setup when present), generates local keys, starts the Docker/Kiri Compose stack and the real UltraContext daemon, and verifies the API and MCP endpoint.
- **Zero-setup harness wiring.** The required `ultracontext` MCP server (HTTP with bearer auth from env, masked everywhere) and the built-in `ultracontext` and `switch` skills are automatically projected into every installed harness. The defaults are locked, backed up before changes, adopt existing unmanaged `ultracontext` configs and never clobber sidecar-less user skills.
- **Always in sync.** Sessions from all supported agents are published to UltraContext on bootstrap, after every refresh or auto-scan, and after migrations. Growing sessions append only their new messages to the existing context.
- **Graceful failure.** If UltraContext is unavailable, the full workbench still opens with a persistent required banner offering Retry, Restart, logs and Settings.

### 🗂 Sessions explorer

- Finds sessions from **Claude Code**, **Codex**, **OpenCode**, **ZCode** and **Antigravity**, including custom locations configured in Settings.
- Incremental, read-only indexing of JSONL transcripts (including compressed Codex rollouts), SQLite stores and Antigravity storage with SQLite FTS5 search.
- Dense split workspace with search, agent/sort/subagent filters, project-or-date grouping, keyboard navigation, a virtualized list and a read-only transcript reader.
- Markdown, code blocks, collapsible tool steps, metadata popovers, models and an outline inspector. Historical tool calls are display-only.

### 🔄 Built-in migration

- Migrate between any pair of the five agents in either direction.
- Preview computes every row in memory and writes nothing. Stale plans are refused if the database or a transcript changed.
- Execution takes a verified SQLite online backup first, writes in one transaction, then verifies by reading the destination — never from process output.
- Existing copies are detected by origin marker and left alone; history and restore are built in. Restore is refused while the destination agent is running.

### 🧩 MCP catalog

- Discovers real MCP configurations from Claude Code, Codex (TOML), OpenCode (JSON/JSONC with XDG), ZCode, Antigravity and Cursor, including project-scoped configs for indexed projects.
- Shows every server with masked configuration, per-harness variants and scopes; secrets never appear in any view or log.
- Imports unmanaged servers with their real command, arguments, environment, URL and headers intact. Writes touch only installed harnesses, with backups and rollback.

### 🛠 Skills catalog

- Scans user, shared (`~/.agents/skills`) and harness skill folders, validates symlinks and `SKILL.md`, reports dangling links separately, dedupes shared copies and flags conflicting content hashes.
- Migrates unmanaged skills into managed copies under `~/.berth/skills` through review-then-bulk-migrate, adopting matching harness copies with sidecars and backups.
- Manages per-harness enablement in a matrix; required UltraContext skills stay locked.

### 📄 Context Files & local-first safety

- Read-only view of `CLAUDE.md`, `AGENTS.md`, memory, rule and configuration files. Settings and configuration previews show keys and value types only because their values can contain credentials.
- Copies are explicit and overwrite-protected with a timestamped backup.
- Preferences and index live locally in SQLite; the renderer never gets filesystem or process access and goes through typed Tauri commands.
- Settings shows agent locations, indexing, UltraContext health/logs, backups, appearance and writer status.

## Screenshots

<p align="center">
  <img src="docs/assets/migration.png" alt="Berth migration preview showing sessions to write, row counts and verification status" width="100%" />
</p>

<p align="center">
  <img src="docs/assets/mcp.png" alt="Berth MCP catalog showing managed UltraContext required and unmanaged servers across harnesses" width="100%" />
</p>

<p align="center">
  <img src="docs/assets/skills.png" alt="Berth skills catalog with managed required skills, unmanaged skills, conflicts and broken links" width="100%" />
</p>

## Requirements

| Requirement | Why |
| --- | --- |
| **macOS 26 or later** | Berth is currently a macOS-only desktop app built for macOS 26+. |
| **Node.js 22+** (with npm) | Runs the UltraContext daemon and performs the one-time local CLI install. |
| **Docker or Kiri** | Runs the local UltraContext Postgres and API containers. |
| **Network on first launch** | Berth downloads the pinned UltraContext runtime stack and CLI into `~/.berth` (reused if already present). |
| Any of Claude Code, Codex, OpenCode, ZCode or Antigravity | Optional — needed only if you want Berth to index and manage those sessions. Cursor is also detected for MCP/skills. |

Isolated `BERTH_HOME` runs (demo data and smoke tests) skip the UltraContext runtime and need no Docker, Node or network.

## Install

### Homebrew (recommended)

```sh
brew tap berth-labs/berth
brew trust berth-labs/berth
brew install --cask berth-labs/berth/berth
```

Upgrade with `brew upgrade --cask berth`, or remove it with `brew uninstall --cask berth` and `brew untap berth-labs/berth`.

### GitHub Releases

Download `Berth-<version>.zip` from [Releases](https://github.com/berth-labs/berth/releases), unzip it and move **Berth.app** to `/Applications`.

> **This build is ad-hoc signed and not notarized.** macOS blocks its first launch. Open **System Settings → Privacy & Security**, click **Open Anyway** for Berth once, or run `xattr -dr com.apple.quarantine /Applications/Berth.app`.

## Quick Start

1. **Install and open Berth.** On first launch Berth prepares UltraContext under `~/.berth` (downloads a pinned stack and CLI, generates local keys, starts Docker/Kiri containers and the daemon). Progress and failures appear in the required UltraContext banner and Settings.
2. **Let Berth wire your harnesses.** Installed harnesses receive the locked `ultracontext` MCP server and `ultracontext` / `switch` skills automatically. Existing unmanaged `ultracontext` configs are adopted and backed up.
3. **Browse and share.** Sessions are indexed and published to UltraContext in the background. Open someone else's harness and ask about the context — or use **Migration** when you want a native copy of a session.
4. **Want a playground?** Create an isolated demo home without touching real data:

```sh
scripts/demo-data.sh /tmp/berth-demo
BERTH_HOME=/tmp/berth-demo build/Berth.app/Contents/MacOS/berth
```

`scripts/demo-data-worst-case.sh DIR` generates layout-stress data; see [Development](docs/DEVELOPMENT.md).

## UltraContext by default

Berth treats UltraContext as a required, always-on shared context layer. The built-in `ultracontext` MCP server uses `ULTRACONTEXT_BASE_URL` (default `http://127.0.0.1:18787/mcp`) and bearer auth from the local env file; every view masks the header. Required defaults are applied only to installed harnesses, backed up before writes and rolled back on failure.

Published session contexts include source, session id, project path and a Berth origin marker. Re-running indexing or refreshing skips unchanged sessions and appends new messages to growing sessions, so switching harnesses sees current context rather than a stale copy.

## Build from source

Requirements for building: macOS 26+, Node.js 22+, Rust 1.85+ stable and Xcode Command Line Tools.

```sh
npm install
npm run tauri dev                # desktop app with Vite HMR
npm run build                    # tsc + production renderer build
npm test                         # Vitest renderer tests
cargo test -p berth-core         # Rust core tests
cargo check --workspace          # workspace check
scripts/make-app-bundle.sh       # Berth.app + zip + SHA-256 in build/
scripts/smoke-test.sh            # bundled-app smoke test on demo data
```

See [Development](docs/DEVELOPMENT.md) for isolated runs, demo fixtures and testing notes.

## How migration stays safe

1. **Preview writes nothing.** The plan is computed in memory from the transcripts and the destination.
2. **Stale plans are refused.** If the database or a transcript changed after planning, you plan again.
3. **Backup first.** A consistent copy is made with SQLite's online-backup API and checked before any write.
4. **One transaction.** All rows are written together. A failure rolls everything back.
5. **Verification reads the database.** Success is decided by independent checks, not by process output.
6. **Originals are untouched.** Source files are checksummed before and after.

## Data & privacy

| What | Where |
| --- | --- |
| App index database | `~/Library/Application Support/Berth/berth.sqlite` (or under `BERTH_HOME`) |
| UltraContext runtime, env, logs, managed skills | `~/.berth/` (`env`, `index/`, `ultracontext/`, `skills/`, `logs/`) |
| Backups | Configured backup directory (defaults to the app's backups folder under Application Support) |
| UI preferences | LocalStorage (`berth.*` keys) |

Berth has no account and no telemetry. It reads your local agent stores and writes only to its own data folder or — after backup — to harness configs/skills and migration destinations you explicitly choose. Secrets stay in files, are masked in MCP/skills/Catalog views and are redacted from log excerpts.

## FAQ

<details>
<summary><strong>What is Berth?</strong></summary>

Berth is a local-first macOS workbench for AI coding agent sessions. It indexes sessions from Claude Code, Codex, OpenCode, ZCode and Antigravity, gives you a fast read-only reader, migrates sessions safely between agents, manages MCP servers and skills across six harnesses including Cursor, and uses UltraContext to share context across harnesses by default.

</details>

<details>
<summary><strong>Is UltraContext really required?</strong></summary>

Yes — Berth’s default cross-harness workflow depends on it. If UltraContext is unavailable (missing Docker, Node, download failure, etc.), the full UI still opens and a persistent required banner shows the failing stage with Retry, Restart, logs and Settings. Isolated `BERTH_HOME` demo/test runs skip the runtime.

</details>

<details>
<summary><strong>Does Berth modify my session files or harness configs?</strong></summary>

Source session stores are never mutated. Migration writes only to the destination you choose, after a verified backup and inside a transaction. Required UltraContext defaults and catalog changes write harness MCP/skill files only for installed harnesses, backing up existing files first and rolling back on failure; sidecar-less user skills are not overwritten.

</details>

<details>
<summary><strong>Why does macOS block the first launch?</strong></summary>

Current releases are ad-hoc signed and not notarized by Apple. Open **System Settings → Privacy & Security** and click **Open Anyway** once, or run `xattr -dr com.apple.quarantine /Applications/Berth.app`.

</details>

<details>
<summary><strong>Does Berth work offline?</strong></summary>

Session browsing, reading, MCP/skills catalogs and migration are local. The first UltraContext setup downloads a pinned runtime stack and CLI (and Docker pulls its base images); after that the local service runs on your Mac. If the network is unavailable during first setup, the required banner reports the failure and you can retry later.

</details>

<details>
<summary><strong>How do I uninstall Berth?</strong></summary>

`brew uninstall --cask berth` removes the app. To also remove local data, delete `~/Library/Application Support/Berth`, `~/.berth`, and the UltraContext container/state under `~/.ultracontext` if you no longer use UltraContext elsewhere. Berth never deletes your agent sessions or harness configuration automatically.

</details>

<details>
<summary><strong>Does Berth run on Windows or Linux?</strong></summary>

Not currently. Berth 0.1 is built for macOS 26+ with Tauri v2; the Rust core and renderer are structured to keep future ports possible.

</details>

## Contributing

Issues and pull requests are welcome! For larger features or behavior changes, please open an issue first to discuss the approach.

- Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup, commands, architecture notes and the PR checklist.
- Check [SUPPORT.md](SUPPORT.md) for where to ask questions.
- Report security vulnerabilities privately as described in [SECURITY.md](SECURITY.md) — never in a public issue.
- By participating, you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

**Tech stack:** Tauri 2 · Rust · React 19 · TypeScript · Tailwind CSS v4 · shadcn/ui · SQLite (FTS5) · UltraContext

## Star History

[![Star History Chart](https://api.star-history.com/svg?repos=berth-labs/berth&type=Date)](https://www.star-history.com/#berth-labs/berth&Date)

## License

MIT © Rıdvan Altun. See [LICENSE](LICENSE).

Third-party components and agent brand marks are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
