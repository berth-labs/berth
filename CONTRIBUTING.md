# Contributing to Berth

Thanks for helping make Berth better. Bug reports, documentation fixes, design feedback and pull requests are all welcome.

## Before you start

- Open an issue for larger features or behavior changes so the approach can be discussed first.
- For security issues, do **not** open a public issue — follow [SECURITY.md](SECURITY.md).
- Read [AGENTS.md](AGENTS.md) for the repository safety rules. The short version:
  - source stores are never mutated;
  - inspection and planning open databases read-only;
  - migration success is decided by reading the destination, never by process output;
  - settings and MCP configuration values are never shown in the UI.

## Development setup

Requirements: macOS 26+, Node.js 22+, Rust 1.85+ stable, Xcode Command Line Tools. Running the desktop app normally also needs Docker or Kiri for the required UltraContext runtime.

```sh
npm install
npm run tauri dev
```

Useful checks:

```sh
npx tsc --noEmit                 # TypeScript strict check
npm test                         # Vitest renderer tests
cargo test -p berth-core         # Rust core tests
cargo check --workspace          # Tauri shell + core compile check
npm run build                    # Production renderer build
scripts/make-app-bundle.sh       # Local Berth.app + zip + checksum
scripts/smoke-test.sh            # Isolated bundled-app smoke test
```

For UI work without your own sessions:

```sh
scripts/demo-data.sh /tmp/berth-demo
BERTH_HOME=/tmp/berth-demo npm run tauri dev
```

`BERTH_HOME` runs use isolated data and skip the UltraContext runtime, so they do not touch your real harness configs or start Docker.

## Where things live

| Path | Purpose |
| --- | --- |
| `crates/berth-core/` | Pure Rust core: agent adapters, index database, migration, Context Files, MCP/Skills catalog, UltraContext runtime and ingest |
| `src-tauri/` | Tauri shell: window, commands, events, app state |
| `src/` | React 19 + TypeScript renderer, shadcn/ui components and feature screens |
| `docs/` | Architecture, data model, migration, development, decisions and release docs |
| `scripts/` | Demo data, worst-case fixture, app bundling, smoke test and release helpers |

Architecture overview: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Development details: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Pull request checklist

- [ ] The change has a clear description and links any related issue.
- [ ] `npx tsc --noEmit`, `npm test`, `cargo test -p berth-core` and `cargo check --workspace` pass.
- [ ] New core behavior has Rust tests; new pure renderer logic has Vitest tests.
- [ ] No secrets, API keys, tokens, personal paths or real session content are included in code, fixtures, screenshots or logs.
- [ ] UI and docs copy is updated when behavior, defaults or file locations change.
- [ ] Source stores stay read-only and any new harness writes back up changed files and can roll back.

Small, focused pull requests are easiest to review. Keep unrelated refactors separate. By contributing, you agree that your contributions are licensed under the project's [MIT License](LICENSE).
