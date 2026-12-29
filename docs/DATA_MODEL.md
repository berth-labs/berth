# Data model

## Normalised session model (`crates/berth-core/src/models.rs`)
- **AgentKind**: `claude-code`, `opencode`, `zcode`, `codex`, `antigravity`.
- **SessionSummary**: `id` (unique), `agent`, `originalId`, `projectId`, `projectPath`, `parentSessionId`, `isSubagent`, `subagentType`, `title`, `createdAt`, `updatedAt`, `messageCount`, `toolCallCount`, `model`, `sourcePath`, `metadata` (every source field kept as JSON), `searchText` (capped excerpt for search only).
- **Ids**
  - Claude main: `claude-code:<project-dir>/<uuid>`
  - Claude subagent: `claude-code:<project-dir>/<parent-uuid>/<agent-id>`
  - OpenCode: `opencode:<session-id>`
  - ZCode: `zcode:<session-id>`
  - Codex: `codex:<session-id>`
  - Antigravity: `antigravity:<trajectory-uuid>`
  - `originalId` is the bare value. The duplicate check uses it.
- **Project**: derived from sessions, grouped by `projectPath` across agents. Key: `project:<sha256(path)[0..16]>`.
- **Message**: `id`, `sessionId`, `ordinal`, `role`, `timestamp`, `model`, `contentParts`, `metadata`.
- **ContentPart**: `text`, `reasoning`, `toolCall`, `toolResult`, `fileReference`, `unknown(kind, raw)`.
- **SourceIssue**: a malformed record, with its byte offset and a preview.

## Native store layouts
- OpenCode 2.4+: `~/.local/share/opencode/opencode.db` with `session_v2`, `session_message`, and `session_part`. Legacy JSON lives under `storage/session`.
- Claude Code: `~/.claude/projects/<encoded>/<session>.jsonl`. A `/cd` writes a `relocated` record; titles prefer `custom-title`, then the first real user line, then `ai-title`.
- ZCode: `~/.zcode/cli/db/db.sqlite`. Deleted rows (`time_deleted`) are skipped. Messages and parts are ordered by `sequence`.
- Codex: `~/.codex/sessions` and `archived_sessions`, as `.jsonl` or `.jsonl.zst`. Titles prefer the thread name when it differs from the first user line.
- Antigravity: product roots under `~/.gemini`. Readable history is `brain/<id>/.system_generated/logs/transcript_full.jsonl`; conversation databases remain a fallback.

## OpenCode legacy rows written by the migration
| Table | Columns written |
|---|---|
| `project` | id (SHA-1 of path), worktree, name, times, `sandboxes = []` |
| `session` | id, project_id, parent_id, slug, directory, path `''`, title, version `claude-code-migrated`, metadata JSON, agent `build`, times |
| `message` | id, session_id, times, data JSON (role, time, parentID for assistant turns, tokens, model) |
| `part` | id, message_id, session_id, times, data JSON (text, reasoning, tool, step-start, step-finish) |

The metadata key `berth_origin` (`{agent, id}`) marks every migrated session. Older OpenCode copies
that still carry `claude_code_origin` remain detectable.

## App database (SQLite with FTS5, `~/Library/Application Support/Berth/berth.sqlite`)
| Table | Purpose |
|---|---|
| `installation` | Last discovery result per agent (JSON) |
| `session` | Indexed metadata. No conversation bodies |
| `session_search` (FTS5) | Title, path and capped text excerpt |
| `source_state` | Per-file scan state for incremental indexing |
| `migration_job` | Runs: status, operation summary, writer version, output excerpts |
| `session_mapping` | Source session → OpenCode session, per job |
| `backup_record` | Backup path, SHA-256, integrity result, counts |
| `validation_result` | Each check's severity, outcome and detail |
| `preference` | Preferences as one JSON document |
| `project` | Legacy. No longer written; projects are derived from `session` |

Foreign keys cascade from `migration_job`. Job rows use an upsert, never `INSERT OR REPLACE`, because REPLACE would
delete the child history. The index is a cache: it can be rebuilt from the source files at any time.

## UltraContext runtime (`~/.berth`)
- `~/.berth/env` — client env (`ULTRACONTEXT_BASE_URL`, `ULTRACONTEXT_API_KEY`) and daemon defaults.
- `~/.berth/index/` — Docker Compose stack (`docker-compose.yml`), downloaded UltraContext `src/`, `schema/init.sql`, `config/.env` and Postgres `db/`.
- `~/.berth/ultracontext/` — locally installed pinned UltraContext CLI (`node_modules/ultracontext/...`).
- `~/.berth/ingest-state.json` — per-session context id, last message count and update timestamp.
- `~/.berth/skills/` — managed skills (`ultracontext`, `switch` are required built-ins).
