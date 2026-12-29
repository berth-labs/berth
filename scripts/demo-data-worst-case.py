"""Writes invented worst-case Claude Code transcripts into a fake home.

Nothing here comes from a real user. The fixture stresses layout and data handling:
short and long titles, unusual scripts and diacritics, markdown-like and script-like
title text, deep and near-identical project paths, missing optional fields, rich
transcript content, huge tool output and an optional bulk set of lightweight sessions.

Usage: python3 scripts/demo-data-worst-case.py DIRECTORY [--bulk N]
"""
import argparse
import json
import uuid
from datetime import datetime, timedelta, timezone
from pathlib import Path

VERSION = "2.1.0"
DEFAULT_BULK = 120
MAX_BULK = 1500
BASE_SESSION_COUNT = 18

PROJECTS = {
    "single": "/Users/demo/projects/atlas-notes",
    "harbor": "/Users/demo/projects/harbor-console",
    "deep": (
        "/Users/demo/Projects/Client.Name/docs/v1.2/2026.Q4/αβγ/テスト/notes.with.dots/final draft/"
        "src/features/grouping/sub/step-01/step-02/step-03/packages/ui/components/data-table/"
        "filters/advanced/saved-views/editor/history"
    ),
    "tail_alpha": "/Users/demo/projects/acme-internal-platform/services/berth-integration/workspace-alpha",
    "tail_beta": "/Users/demo/projects/acme-internal-platform/services/berth-integration/workspace-beta",
    "long_project": "/Users/demo/projects/customer-observability-pipeline-with-very-long-descriptive-name-for-layout-stress",
    "bulk": "/Users/demo/projects/bulk-stress",
}

LONG_TITLE = (
    "Rework the session reader layout so long markdown responses, nested lists, wide code blocks and oversized "
    "tool results stay readable, then tighten spacing, verify the outline and trim metadata before the design review"
)
IDENTIFIER_TITLE = (
    "berth_worst_case_identifier_0123456789_abcdefghijklmnopqrstuvwxyz_"
    "ABCDEFGHIJKLMNOPQRSTUVWXYZ_0123456789_unbroken_token_for_layout_stress"
)
EMOJI_TITLE = "🚀 Ship the worst-case fixture before Friday's design review — check every layout ✅"
DIACRITICS_TITLE = "Ångström Café — ğüşiöç İstanbul, Łódź, naïve façade, Œuvre, tall glyphs ÄÖÜ ß"
JAPANESE_TITLE = "セッション一覧の表示崩れを修正して、長いタイトルと絵文字のレイアウトを確認する"
ARABIC_TITLE = "مراجعة تخطيط قائمة الجلسات مع العناوين الطويلة والرموز التعبيرية"
CYRILLIC_TITLE = "Проверка длинных заголовков и переносов строк в списке сессий"
CODE_TITLE = (
    "Fix `ReaderOutline` rows with \"quotes\", **asterisks**, _underscores_, "
    "and <script>alert('literal')</script> text"
)


def encode(path):
    return path.replace("/", "-")


def stable_uuid(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, f"berth-worst-case:{name}"))


def sid(key):
    return stable_uuid("session:" + key)


def utc(text):
    return datetime.strptime(text, "%Y-%m-%dT%H:%M:%S").replace(tzinfo=timezone.utc)


def format_stamp(dt):
    return dt.strftime("%Y-%m-%dT%H:%M:%S.") + f"{dt.microsecond // 1000:03d}Z"


def tool(name, key, **inputs):
    return {
        "type": "tool_use",
        "id": "toolu_" + uuid.uuid5(uuid.NAMESPACE_URL, f"berth-worst-case:tool:{key}").hex[:12],
        "name": name,
        "input": inputs,
    }


class Transcript:
    def __init__(self, cwd, session_id, start, *, version=VERSION, model="claude-opus-demo",
                 sidechain=False, agent_id=None, key=None):
        self.cwd = cwd
        self.session_id = session_id
        self.clock = start
        self.version = version
        self.model = model
        self.sidechain = sidechain
        self.agent_id = agent_id
        self.key = key or session_id
        self.parent = None
        self.lines = []
        self.counter = 0

    def _stamp(self):
        self.clock += timedelta(seconds=7)
        return format_stamp(self.clock)

    def _base(self, kind, **extra):
        self.counter += 1
        record = {
            "parentUuid": self.parent,
            "isSidechain": self.sidechain,
            "type": kind,
            "uuid": stable_uuid(f"{self.key}:line:{self.counter}"),
            "timestamp": self._stamp(),
            "cwd": self.cwd,
            "sessionId": self.session_id,
        }
        if self.version is not None:
            record["version"] = self.version
        if self.agent_id is not None:
            record["agentId"] = self.agent_id
        record["gitBranch"] = "main"
        record.update(extra)
        return record

    def _append(self, record):
        self.parent = record["uuid"]
        self.lines.append(record)

    def user(self, text, **extra):
        record = self._base("user", **extra)
        record["message"] = {"role": "user", "content": text}
        self._append(record)

    def user_blocks(self, blocks, **extra):
        record = self._base("user", **extra)
        record["message"] = {"role": "user", "content": blocks}
        self._append(record)

    def assistant(self, message_id, blocks, *, record_extra=None):
        record = self._base("assistant", **(record_extra or {}))
        message = {
            "role": "assistant",
            "content": blocks,
            "usage": {"input_tokens": 120, "output_tokens": 240},
        }
        if message_id is not None:
            message["id"] = message_id
        if self.model is not None:
            message["model"] = self.model
        record["message"] = message
        self._append(record)

    def tool_result(self, tool_use_id, output, *, is_error=False, string_content=False, record_extra=None):
        record = self._base("user", **(record_extra or {}))
        content = output if string_content else [{"type": "text", "text": output}]
        record["message"] = {
            "role": "user",
            "content": [{
                "type": "tool_result",
                "tool_use_id": tool_use_id,
                "content": content,
                "is_error": is_error,
            }],
        }
        self._append(record)

    def system(self, subtype, text):
        record = self._base("system", subtype=subtype, content=text)
        self._append(record)

    def attachment(self, attachment):
        record = self._base("attachment", attachment=attachment)
        self._append(record)

    def progress(self):
        record = self._base("progress", data={"type": "hook_progress", "hookEvent": "PostToolUse"})
        self._append(record)

    def title(self, text):
        self.lines.append({"type": "custom-title", "customTitle": text, "sessionId": self.session_id})

    def write(self, path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            "\n".join(json.dumps(line, ensure_ascii=False) for line in self.lines) + "\n",
            encoding="utf-8",
        )


class Home:
    def __init__(self, root):
        self.root = root
        self.projects = root / ".claude/projects"
        self.sessions = 0

    def project_dir(self, cwd):
        encoded = encode(cwd)
        size = len(encoded.encode("utf-8"))
        if size > 250:
            raise ValueError(f"encoded project folder is {size} bytes, too close to the file-name limit")
        return self.projects / encoded

    def write_main(self, transcript):
        path = self.project_dir(transcript.cwd) / f"{transcript.session_id}.jsonl"
        transcript.write(path)
        self.sessions += 1
        return path

    def write_subagent(self, cwd, parent_id, key, transcript, meta):
        subagents = self.project_dir(cwd) / parent_id / "subagents"
        agent_name = "agent-" + uuid.uuid5(uuid.NAMESPACE_URL, f"berth-worst-case:agent:{key}").hex[:16]
        transcript.write(subagents / f"{agent_name}.jsonl")
        (subagents / f"{agent_name}.meta.json").write_text(
            json.dumps(meta, ensure_ascii=False), encoding="utf-8"
        )
        self.sessions += 1

    def write_raw(self, cwd, session_id, lines):
        path = self.project_dir(cwd) / f"{session_id}.jsonl"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            "\n".join(json.dumps(line, ensure_ascii=False) for line in lines) + "\n",
            encoding="utf-8",
        )
        self.sessions += 1
        return path


def simple_session(home, key, cwd, title, start, user_text, assistant_text,
                   *, version=VERSION, model="claude-opus-demo"):
    session_id = sid(key)
    t = Transcript(cwd, session_id, start, version=version, model=model, key=key)
    t.user(user_text)
    t.assistant(
        "msg_" + uuid.uuid5(uuid.NAMESPACE_URL, "berth-worst-case:" + key).hex[:12],
        [{"type": "text", "text": assistant_text}],
    )
    if title is not None:
        t.title(title)
    home.write_main(t)
    return session_id


def rich_session(home):
    key = "harbor-rich"
    session_id = sid(key)
    cwd = PROJECTS["harbor"]
    t = Transcript(cwd, session_id, utc("2026-12-28T10:00:00"), key=key)

    t.user("""# Reader stress checklist

Please check the **reader** with *mixed* formatting, `inline code`, a [link](https://example.invalid/reader), and a literal <script>alert("literal text")</script> tag.

- Headings, bullets and numbered lists
- Blockquotes that wrap across several lines
- Fenced code blocks with lines much wider than the column

1. Confirm long lines scroll instead of pushing the reader wider.
2. Confirm every tool result can be expanded with Show all.
3. Confirm the outline lists each turn once.

> "Simplicity is prerequisite for reliability." A quoted sentence long enough to wrap in a narrow column.

```ts
export function worstCaseSummary(sessions: SessionSummary[], groupedBy?: ProjectSummary): Record<string, number> {
  return {};
}
```""")

    read_timeline = tool(
        "Read", "rich-read-timeline",
        file_path=f"{cwd}/src/features/sessions/SessionTimeline.tsx", offset=1, limit=4000,
    )
    edit_timeline = tool(
        "Edit", "rich-edit-timeline",
        file_path=f"{cwd}/src/features/sessions/SessionTimeline.tsx",
        old_string="timeline.scrollTo(turn.id)",
        new_string="timeline.scrollTo(turn.id, anchor: .top)",
    )
    wide_payload = json.dumps({
        "identifier": "wide-code-line",
        "columns": [
            {
                "name": f"column_{i:02d}",
                "description": "a deliberately wide row that should scroll horizontally instead of wrapping the whole reader layout",
            }
            for i in range(4)
        ],
        "items": list(range(30)),
    }, separators=(",", ":"))

    thinking = (
        "The prompt mixes markdown, raw angle-bracket text and a code fence. Render text as markdown, "
        "keep tool output read-only, and let wide lines scroll instead of stretching the layout."
    )
    t.assistant(
        "msg_harbor_rich_1",
        [
            {"type": "thinking", "thinking": thinking},
            {"type": "text", "text": (
                "## Plan\n\n"
                "I will keep the **timeline** grouped by `message.id` and verify three surfaces:\n\n"
                "1. The **list column** at its narrowest width.\n"
                "2. The **reader** with wide code blocks and a large tool result.\n"
                "3. The **outline** with many turns and long titles.\n\n"
                "> Tool calls stay display-only. Nothing here runs a command.\n\n"
                "```json\n" + wide_payload + "\n```"
            )},
            read_timeline,
        ],
        record_extra={
            "requestId": "req_harbor_rich_1",
            "userType": "external",
            "permissionMode": "acceptEdits",
            "extraMetadata": {"nested": [1, 2, 3], "note": "kept raw"},
        },
    )
    # A second assistant record with the same message.id is grouped into the same logical message.
    t.assistant("msg_harbor_rich_1", [edit_timeline], record_extra={"requestId": "req_harbor_rich_1"})

    long_lines = ["0001 │ // Generated file excerpt used to exercise the Show all toggle in a code block."]
    for i in range(2, 161):
        padding = " // padding " + ("abcdefghij" * 6)
        long_lines.append(
            f"{i:04d} │ if let session = sessions.first(where: {{ $0.id == identifier }}) "
            f"{{ rows.append(session.title) }}{padding}"
        )
    long_lines.append(
        "0161 │ let deliberatelyWideLine = \"" + ("wide-token-" * 90) + "\" // sentinel: end-of-large-result"
    )
    large_output = "\n".join(long_lines)
    if len(large_output) <= 10_000:
        raise ValueError("large tool result must exceed 10,000 characters")

    t.tool_result(
        read_timeline["id"], large_output,
        record_extra={
            "toolUseResult": {
                "type": "text",
                "file": {
                    "filePath": f"{cwd}/src/features/sessions/SessionTimeline.tsx",
                    "numLines": len(long_lines),
                    "startLine": 1,
                    "totalLines": len(long_lines),
                },
            }
        },
    )
    t.tool_result(edit_timeline["id"], "The file has been updated.")

    bash_check = tool(
        "Bash", "rich-bash-check",
        command=(
            "scripts/verify-reader.sh --only timeline --filter worst-case --repeat 3 --verbose "
            "--report build/reports/worst-case-reader-layout-check-with-a-very-long-name.txt"
        ),
        description="Run the worst-case reader checks",
    )
    t.assistant("msg_harbor_rich_2", [
        {"type": "text", "text": "The read succeeded. Next I will run the **reader checks** and inspect the error output."},
        bash_check,
    ])
    t.tool_result(
        bash_check["id"],
        "Error: 2 layout assertions failed\n"
        "  - expected the outline count to equal 9, found 8\n"
        "  - expected the wide code block to scroll horizontally\n"
        "Command exited with status 1.",
        is_error=True, string_content=True,
    )

    read_outline = tool("Read", "rich-read-outline", file_path=f"{cwd}/src/features/sessions/ReaderOutline.tsx")
    read_grouping = tool("Read", "rich-read-grouping", file_path=f"{cwd}/src/lib/sessionGrouping.ts")
    t.assistant("msg_harbor_rich_3", [
        {"type": "text", "text": "### Follow-up reads\n\n- `ReaderOutline.tsx`\n- `sessionGrouping.ts`"},
        read_outline,
        read_grouping,
    ])
    t.tool_result(read_outline["id"], "export function ReaderOutline() { ... }")
    t.tool_result(read_grouping["id"], "export const SessionGrouping = { ... }")

    t.assistant("msg_harbor_rich_4", [
        {"type": "text", "text": "Checking one **unsupported** assistant block so the reader shows its fallback callout."},
        {
            "type": "server_tool_use",
            "id": "srv_search_1",
            "name": "web_search",
            "input": {"query": "scroll view horizontal code block layout"},
        },
    ])
    t.user_blocks([
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB"}},
        {"type": "text", "text": "Attached screenshot placeholder for the reader layout."},
    ], requestId="req_harbor_rich_image")
    t.system("compact_boundary", "Conversation compacted — earlier context summarized.")
    t.attachment({
        "type": "file",
        "fileName": f"{cwd}/README.md",
        "content": {
            "type": "text",
            "file": {"filePath": f"{cwd}/README.md", "content": "# Harbor Console\n\nInvented attachment payload."},
        },
    })
    t.progress()
    t.title(LONG_TITLE)
    home.write_main(t)
    return session_id


def nested_subagents(home, parent_session_id):
    cwd = PROJECTS["harbor"]
    explore_key = "harbor-sub-explore"
    explore = Transcript(
        cwd, parent_session_id, utc("2026-12-28T10:04:00"),
        sidechain=True, agent_id=sid(explore_key), key=explore_key,
    )
    explore.user("Map every surface that renders a session title, including the list, the reader header and the outline.")
    grep = tool("Grep", "sub-grep-title", pattern="session.title", path="src")
    explore.assistant("msg_sub_explore_1", [
        {"type": "text", "text": "Searching for every place the title is drawn."}, grep,
    ])
    explore.tool_result(
        grep["id"],
        "src/features/sessions/SessionReaderHeader.tsx:37  <h1>{session.title}</h1>\n"
        "src/features/sessions/SessionListRow.tsx:48  <span>{session.title}</span>\n"
        "src/features/sessions/ReaderOutline.tsx:160  <span>{entry.title}</span>",
    )
    explore.assistant("msg_sub_explore_2", [
        {"type": "text", "text": "Three surfaces draw titles: the list row, the reader header and the outline."},
    ])
    home.write_subagent(
        cwd, parent_session_id, "sub-explore", explore,
        {"agentType": "Explore", "description": "Map every surface that renders a session title"},
    )

    plan_key = "harbor-sub-plan"
    plan = Transcript(
        cwd, parent_session_id, utc("2026-12-28T10:05:00"),
        sidechain=True, agent_id=sid(plan_key), key=plan_key,
    )
    plan.user("Draft layout checks for the worst-case fixture: long titles, deep paths, huge tool output and unknown records.")
    plan.assistant("msg_sub_plan_1", [
        {"type": "thinking", "thinking": "Group the checks by screen so nothing is missed."},
        {"type": "text", "text": (
            "1. Sessions list: narrow column, long titles, Unicode titles.\n"
            "2. Reader: wide code blocks, Show all, error tool result.\n"
            "3. Outline: many turns.\n"
            "4. Projects: deep path and similar tails."
        )},
    ])
    home.write_subagent(
        cwd, parent_session_id, "sub-plan", plan,
        {"agentType": "Plan", "description": "Draft layout checks for the worst-case fixture"},
    )


def orphan_subagent(home):
    cwd = PROJECTS["harbor"]
    missing_parent = sid("missing-parent")
    key = "orphan-agent"
    orphan = Transcript(
        cwd, missing_parent, utc("2026-12-09T11:00:00"),
        sidechain=True, agent_id=sid(key), key=key,
    )
    orphan.user("Find leftovers from a parent transcript that no longer exists.")
    orphan.assistant("msg_orphan_1", [
        {"type": "text", "text": "The parent transcript is missing, so this subagent is shown on its own."},
    ])
    orphan.title("Orphan subagent — parent transcript missing")
    home.write_subagent(
        cwd, missing_parent, "orphan", orphan,
        {"agentType": "Explore", "description": "Orphan subagent whose parent transcript is missing"},
    )


def file_references_session(home):
    key = "harbor-files"
    session_id = sid(key)
    cwd = PROJECTS["harbor"]
    t = Transcript(cwd, session_id, utc("2026-12-09T14:20:00"), key=key)
    t.user("Read the four reader files and list which ones need the long-line fix.")
    files = [
        f"{cwd}/src/features/sessions/SessionReaderHeader.tsx",
        f"{cwd}/src/features/sessions/SessionAssistantTurn.tsx",
        f"{cwd}/src/features/sessions/SessionStepRow.tsx",
        f"{cwd}/src/features/sessions/CodeBlock.tsx",
    ]
    calls = [tool("Read", f"refs-read-{i}", file_path=path) for i, path in enumerate(files)]
    t.assistant("msg_harbor_files_1", [{"type": "text", "text": "I'll inspect each file in turn."}] + calls)
    for i, call in enumerate(calls):
        name = files[i].rsplit("/", 1)[-1]
        t.tool_result(call["id"], f"// {name}\n// {40 + i * 15} lines read.")
    t.assistant("msg_harbor_files_2", [
        {"type": "text", "text": "All four files handle long lines; `CodeBlock` holds the Show all toggle."},
    ])
    t.title(EMOJI_TITLE)
    home.write_main(t)


def fallback_session(home):
    key = "harbor-fallback"
    session_id = sid(key)
    cwd = PROJECTS["harbor"]
    t = Transcript(cwd, session_id, utc("2026-12-28T08:00:00"), version=None, model=None, key=key)
    t.user(
        "Explain why the fallback title truncates this very long first prompt line at the documented limit "
        "without dropping diacritics such as café, naïve, Ångström and İstanbul, and without showing a raw line break."
    )
    t.assistant(None, [{
        "type": "text",
        "text": "The fallback title is the first prompt line, capped with an ellipsis. No model or version was recorded for this session.",
    }])
    home.write_main(t)


def empty_fallback_session(home):
    session_id = sid("harbor-empty")
    home.write_raw(PROJECTS["harbor"], session_id, [{
        "type": "file-history-snapshot",
        "messageId": stable_uuid("snapshot-message"),
        "snapshot": {"trackedFileBackups": {}, "timestamp": "2026-12-20T07:00:00.000Z"},
        "isSnapshotUpdate": False,
    }])


BULK_DATES = [
    utc("2026-12-28T07:00:00"),
    utc("2026-12-27T18:00:00"),
    utc("2026-12-09T12:00:00"),
    utc("2026-11-30T22:00:00"),
    utc("2026-01-15T07:30:00"),
]
BULK_PHRASES = [
    "layout stress row",
    "bulk list scroll check",
    "long title truncation check",
    "tool result paging check",
    "outline count check",
]


def bulk_sessions(home, count):
    if count == 0:
        return
    cwd = PROJECTS["bulk"]
    folder = home.project_dir(cwd)
    folder.mkdir(parents=True, exist_ok=True)
    for index in range(1, count + 1):
        key = f"bulk-{index:04d}"
        session_id = sid(key)
        start = BULK_DATES[(index - 1) % len(BULK_DATES)] + timedelta(
            minutes=index % 240, seconds=(index * 7) % 60
        )
        if index % 53 == 0:
            title = (
                f"Bulk session {index:04d} — review every long-running layout edge case across the list, reader "
                "and outline, then confirm the last row is still reachable without dropping a frame"
            )
        elif index % 17 == 0:
            title = f"バルク {index:04d}: セッション一覧の行間と省略表示を確認する"
        elif index % 11 == 0:
            title = f"🚀 Bulk {index:04d}: emoji row ✅"
        else:
            title = f"Bulk session {index:04d} — {BULK_PHRASES[index % len(BULK_PHRASES)]}"
        user_uuid = stable_uuid(f"{key}:line:1")
        lines = [
            {
                "parentUuid": None,
                "isSidechain": False,
                "type": "user",
                "uuid": user_uuid,
                "timestamp": format_stamp(start + timedelta(seconds=7)),
                "cwd": cwd,
                "sessionId": session_id,
                "version": VERSION,
                "gitBranch": "main",
                "message": {"role": "user", "content": f"Bulk prompt {index}: check list row layout."},
            },
            {
                "parentUuid": user_uuid,
                "isSidechain": False,
                "type": "assistant",
                "uuid": stable_uuid(f"{key}:line:2"),
                "timestamp": format_stamp(start + timedelta(seconds=14)),
                "cwd": cwd,
                "sessionId": session_id,
                "version": VERSION,
                "gitBranch": "main",
                "message": {
                    "id": f"msg_bulk_{index:04d}",
                    "role": "assistant",
                    "model": "claude-opus-demo",
                    "content": [{
                        "type": "text",
                        "text": f"Bulk reply {index} with `inline code` and a short list:\n\n- first item\n- second item",
                    }],
                    "usage": {"input_tokens": 40, "output_tokens": 60},
                },
            },
            {"type": "custom-title", "customTitle": title, "sessionId": session_id},
        ]
        (folder / f"{session_id}.jsonl").write_text(
            "\n".join(json.dumps(line, ensure_ascii=False) for line in lines) + "\n",
            encoding="utf-8",
        )
        home.sessions += 1


def main():
    parser = argparse.ArgumentParser(
        description="Writes invented worst-case Claude Code transcripts into a fake home."
    )
    parser.add_argument("directory", type=Path)
    parser.add_argument(
        "--bulk", type=int, default=DEFAULT_BULK,
        help=f"extra lightweight sessions (0-{MAX_BULK}, default {DEFAULT_BULK})",
    )
    args = parser.parse_args()
    if args.bulk < 0 or args.bulk > MAX_BULK:
        parser.error(f"--bulk must be between 0 and {MAX_BULK}")

    for path in PROJECTS.values():
        if len(encode(path).encode("utf-8")) > 250:
            raise SystemExit(f"fixture path encodes past the folder-name limit: {path}")

    home = Home(args.directory)

    simple_session(
        home, "single-session", PROJECTS["single"], "X", utc("2026-12-28T08:30:00"),
        "Rename the scratch note to the final name.",
        "Renamed the note.",
    )

    rich_id = rich_session(home)
    nested_subagents(home, rich_id)
    orphan_subagent(home)

    simple_session(
        home, "harbor-identifier", PROJECTS["harbor"], IDENTIFIER_TITLE, utc("2026-12-28T09:10:00"),
        "Check how an unbroken identifier wraps or truncates in the list, header and outline.",
        "It truncates at the tail in list rows and wraps where full text is needed.",
    )
    file_references_session(home)
    simple_session(
        home, "harbor-diacritics", PROJECTS["harbor"], DIACRITICS_TITLE, utc("2026-12-09T16:40:00"),
        "Vérifiez les accents, les cédilles et les lettres hautes dans les titres : Ångström, İstanbul, Łódź, façade.",
        "Les glyphes hauts et les diacritiques restent dans la ligne sans rogner le texte.",
    )
    simple_session(
        home, "harbor-japanese", PROJECTS["harbor"], JAPANESE_TITLE, utc("2026-01-15T08:05:00"),
        "セッション一覧とリーダーの長いタイトルの表示を確認してください。",
        "長いタイトルは末尾で省略され、ヘッダーでは2行まで表示されます。",
    )
    simple_session(
        home, "harbor-arabic", PROJECTS["harbor"], ARABIC_TITLE, utc("2025-12-31T23:45:00"),
        "راجع تخطيط قائمة الجلسات مع عنوان طويل ونص مختلط مع English.",
        "يتم قص العنوان الطويل من النهاية مع الحفاظ على اتجاه النص.",
    )
    simple_session(
        home, "harbor-cyrillic", PROJECTS["harbor"], CYRILLIC_TITLE, utc("2024-02-29T12:00:00"),
        "Проверь, как длинный заголовок переносится в списке и в шапке читалки.",
        "В списке заголовок обрезается, а в шапке занимает не больше двух строк.",
    )
    simple_session(
        home, "harbor-code-title", PROJECTS["harbor"], CODE_TITLE, utc("2026-12-28T11:30:00"),
        "The title contains markdown-like text, quotes and a script tag. Make sure it renders as plain text.",
        "It renders literally; no markup or script content is interpreted.",
    )
    fallback_session(home)
    empty_fallback_session(home)

    simple_session(
        home, "deep-path", PROJECTS["deep"], "Deep workspace path with spaces, dots and unicode",
        utc("2026-03-01T13:15:00"),
        "The workspace lives in a deep folder with spaces, dots and non-Latin names. Check the project header and path chip.",
        "The path truncates from the tail and keeps the final folder visible.",
    )
    simple_session(
        home, "tail-alpha", PROJECTS["tail_alpha"], "Alpha workspace — shared prefix, different tail",
        utc("2026-12-09T09:05:00"),
        "Check that project names sharing a long prefix can still be told apart at the end.",
        "The tail stays visible when the path is shortened.",
    )
    simple_session(
        home, "tail-beta", PROJECTS["tail_beta"], "Beta workspace — shared prefix, different tail",
        utc("2026-01-15T09:05:00"),
        "Compare this workspace with the alpha one that shares the same long prefix.",
        "Only the last few characters differ, so the tail must stay readable.",
    )
    simple_session(
        home, "long-project-name", PROJECTS["long_project"], "Long project name layout stress",
        utc("2025-06-15T10:10:00"),
        "Check a project whose final path component is very long.",
        "The project name truncates without hiding the session count or date.",
    )

    base = home.sessions
    if base != BASE_SESSION_COUNT:
        raise SystemExit(f"expected {BASE_SESSION_COUNT} base sessions, wrote {base}")
    bulk_sessions(home, args.bulk)
    print(
        f"wrote {home.sessions} Claude Code sessions "
        f"({base} base + {args.bulk} bulk) to {home.projects}"
    )


if __name__ == "__main__":
    main()
