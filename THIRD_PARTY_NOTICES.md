# Third-party notices

## Agent logos
Berth shows the logos of the agents it reads, only to identify them. They are drawn from the
owners' published artwork, unchanged in shape and colour. Berth is not affiliated with or
endorsed by their owners.

- Claude and the Claude logo are trademarks of Anthropic, PBC.
- OpenCode and the OpenCode logo are trademarks of Anomaly. Source: https://opencode.ai/brand
- ZCode, Codex, Antigravity and Cursor are identified by their names and marks; all trademarks belong to their owners.

## Linked dependencies

Berth is built with open-source libraries; their licence texts are distributed with the packages in
`node_modules` and in the Cargo registry.

### Rust crates
- **tauri** (MIT/Apache-2.0) and **tauri-build** (MIT/Apache-2.0) — desktop shell.
- **rusqlite** and bundled **SQLite** (MIT; SQLite is public domain) — local index and destination stores.
- **flate2** (MIT/Apache-2.0) and **tar** (MIT/Apache-2.0) — pinned UltraContext archive extraction.
- **serde** / **serde_json** (MIT/Apache-2.0), **chrono** (MIT/Apache-2.0), **uuid** (Apache-2.0/MIT), **sha2** (MIT/Apache-2.0), **hex** (MIT/Apache-2.0), **regex** (MIT/Apache-2.0), **thiserror** (MIT/Apache-2.0), **walkdir** (MIT/Unlicense), **zstd** (MIT), **toml_edit** (MIT/Apache-2.0), **jsonc-parser** (MIT), **ureq** (MIT/Apache-2.0), **rfd** (MIT).

### JavaScript packages
- **React** / **React DOM** (MIT), **TypeScript** (Apache-2.0), **Vite** (MIT), **Tailwind CSS** (MIT), **shadcn/ui** component sources (MIT), **Radix UI** primitives (MIT), **lucide-react** (ISC), **Zustand** (MIT), **TanStack Query** and **TanStack Virtual** (MIT), **cmdk** (MIT), **sonner** (MIT), **react-markdown** (MIT), **remark-gfm** (MIT), **rehype-highlight** (MIT), **highlight.js** (BSD-3-Clause), **react-resizable-panels** (MIT), **class-variance-authority** (Apache-2.0), **clsx** (MIT), **tailwind-merge** (MIT), **tw-animate-css** (MIT).

## UltraContext
Berth installs and runs a pinned build of **UltraContext** (Apache-2.0) as its required local context
runtime and MCP server. The upstream runtime stack and CLI are downloaded from their pinned release
sources at setup time; their licence texts are retained with the installed files under `~/.berth`.

## Agent brand marks
- Claude mark path: Anthropic brand artwork, used only to identify Claude Code sessions. Claude and the Claude logo are trademarks of Anthropic, PBC.
- OpenCode frame: Anomaly brand artwork, used only to identify OpenCode sessions. OpenCode and the OpenCode logo are trademarks of Anomaly.

## Fonts
The interface uses the system fonts provided by macOS (SF Pro and SF Mono); no font files are bundled.
