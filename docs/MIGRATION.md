# Migration

Berth migrates sessions between Claude Code, OpenCode, ZCode, Codex and Antigravity with built-in
writers. It needs no other tool. Nothing runs outside the app bundle, and writers use the local stores
directly.

## Scope
- Direction: any supported agent to any other. A pair whose source and destination are the same agent is blocked.
- Claude Code as a destination creates new transcript files. Existing transcripts are never opened for writing.
- Unit of work: a session, a subagent, or both. Selecting a subagent also includes its parent.
  Selecting a parent includes all of its subagents. The preview shows the exact set.

## Pipeline
```
select ──► plan (read-only) ──► confirm ──► backup ──► write (one transaction) ──► verify ──► record
             │                                 │                                    │
             │  rows built in memory           │  SQLite online backup              │  reads the database
             │  destination never written      │  + quick_check + SHA-256           │  directly, never the
             │                                 │                                    │  process result
```

## Planning (never writes)
- Reads the index and the destination. Builds every row in memory with the same mapping used for writing.
- Shows: sessions, messages, parts, tool calls, projects, and any records with no destination equivalent.
- Computes a signature of the destination and a SHA-256 of each source file.
- Blocks when: the destination is missing or its schema is not supported; a session id is duplicated in
  the source; a subagent's parent already exists elsewhere (it cannot be linked correctly); a
  selected session is unknown; source and destination are the same agent.
- Warns when: the destination agent is running; an existing copy is older than its source.

## Execution
1. Refuses if the destination signature changed since planning, or any transcript changed.
2. Takes a verified backup first. A backup failure stops the run with nothing written.
3. Rebuilds the rows from the transcripts and writes them in a single transaction. Any failure rolls
   the whole write back.
4. Verifies by reading the destination (see below) and records the job, mappings, and results.

## Row mapping
Every writer reads the normalised conversation: user prompts, assistant turns, reasoning, tool calls and
tool results. Counts compare user prompts and tool calls, not raw message totals.

### OpenCode
When v2 tables exist, sessions are written to `session_v2`, `session_message` and `session_part`. Older
databases that still have the legacy tables use the mapping below.

### OpenCode legacy tables
| Claude Code | OpenCode |
|---|---|
| Working directory of the session | `project` (id = SHA-1 of the path, 40 hex) and `session.directory` |
| Session | `session` (id `ses_` + 26 characters derived from the origin id) |
| Subagent | `session.parent_id` pointing at the parent's OpenCode id |
| User record with text | `message` (role user) + `part` (type text) |
| Assistant records sharing one `message.id` | one `message` (role assistant), `parentID` = the preceding user message |
| `thinking` block | `part` type reasoning |
| `text` block | `part` type text |
| `tool_use` | `part` type tool, with input |
| `tool_result` in a later user record | attached to its tool part as `state.output` (status `error` when `is_error`) |
| Usage counts | `tokens` on the assistant message and step-finish part |
| System and attachment records | not written; counted and reported as unmapped |

Identifiers are derived from the origin id, so the same transcript always maps to the same ids.
The origin is stored as `metadata.berth_origin`. Older copies that still carry
`claude_code_origin` remain detectable. The same key identifies existing copies and prevents duplicates.

Renderer requirements are satisfied while writing: every assistant turn is preceded by `step-start`
(with a time) and closed by `step-finish` (with the native fields), and every tool state has a time block.

## Verification (reads the destination, never the process result)
| Check | Severity | Meaning |
|---|---|---|
| `database.integrity` | error | `PRAGMA quick_check` is ok |
| `source.unchanged` | error | transcripts still match the planned SHA-256 |
| `sessions.present` | error | every planned session exists with its origin |
| `sessions.noUnexpected` | error | no session appeared that was not planned |
| `subagents.parentLink` | error | each subagent's `parent_id` is its parent's id |
| `messages.present` | error | migrated sessions contain messages |
| `messages.userPrompts` | warning | user rows equal the source prompt count |
| `toolCalls.parity` | warning | tool parts equal the source tool calls |
| `alreadyMigrated.untouched` | error | existing copies keep their message counts |
| `openCode.visible` | warning | OpenCode's own API lists the sessions, when the service is running |
| `records.unmapped` | warning | records with no destination equivalent (reported, not dropped) |

Outcome: any failed error check → `failedVerification`. Only warnings → `succeededWithWarnings`.
Otherwise `succeeded`.

## Reference data
The row shapes were checked against OpenCode 2.1.4 databases on this Mac, including sessions written by an
earlier writer. The counts of user prompts and tool calls for the Chronomap project match those
existing copies exactly (35 prompts and 356 tool calls across its five sessions). Total message counts differ
by design, because assistant turns are grouped per response.

## Restore
Restore replaces the live destination with a chosen backup. It is refused while the destination agent is
running. A pre-restore copy of the current state is always taken first. File destinations restore by
putting index files back and deleting the files the job created.

## Known limits
- Existing copies are never updated. Newer messages in Claude Code are not added to an earlier copy.
- Subagents whose parent already exists elsewhere are blocked.
- Transcript records of kind system and attachment are not written.
- A destination whose schema has drifted is refused rather than guessed.
