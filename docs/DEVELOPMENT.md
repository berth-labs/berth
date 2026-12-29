# Development

## Requirements

macOS 26 or later, Node.js 22 or later, Rust 1.85+ (stable), Xcode Command Line Tools. Tauri v2 downloads the
WebKit bindings through Cargo. Running the desktop app normally also needs Docker or Kiri for UltraContext;
the first launch downloads a pinned UltraContext stack and CLI into `~/.berth`.

## Commands

```sh
npm install                      # JS dependencies
npm run tauri dev                # run the desktop app with Vite HMR
npm run build                    # tsc + Vite production build
npm test                         # Vitest renderer tests
npx tsc --noEmit                 # TypeScript check
cargo test -p berth-core         # Rust core tests (adapters, migration, harness, context, remote)
cargo check --workspace          # Rust workspace check
scripts/make-app-bundle.sh       # Tauri app bundle → build/Berth.app, zip and sha256
scripts/smoke-test.sh            # launches the bundle on a demo home and checks indexing
scripts/demo-data.sh DIRECTORY   # fake home with invented sessions
scripts/demo-data-worst-case.sh DIRECTORY [--bulk N]
                                 # layout-stress fake home: unusual titles/paths, rich transcripts,
                                 # broken symlinks, default 120 bulk rows
```

For a universal bundle, install both Rust targets:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
TAURI_TARGET=universal-apple-darwin scripts/make-app-bundle.sh
```

## Isolated runs with `BERTH_HOME`

Setting `BERTH_HOME` makes the app use that directory as its home, including the app database at
`Library/Application Support/Berth/berth.sqlite` and `~/.berth` inside it, and removes
real host data-location variables. The UltraContext runtime is skipped in this mode, so demo and smoke
runs need no Docker or network.

## Testing notes

- `cargo test -p berth-core` covers agent adapters with temp fixtures (including compressed Codex
  rollouts and Antigravity protobuf storage), migration planning/execution/verification/backup/restore,
  harness discovery/codecs/migration/defaults, context redaction/copy and UltraContext runtime/ingest with
  fake process/HTTP ports (including network archive extraction, CLI install, key provisioning and
  incremental context updates).
- `npm test` covers renderer formatters and the Sessions turn builder/workspace. Add tests for new pure
  helpers under `src/**/__tests__`.
- Tauri commands are thin wrappers over `berth-core` plus `AppState`; keep business logic in the core.
- The renderer is sandboxed with CSP; it never touches files or processes directly. Add new capabilities
  only through typed commands registered in `src-tauri/src/lib.rs`.
