use serde_json::Value;
use berth_core::agents::claude::{
    ClaudeCodeAdapter, ClaudeCodeDestination, ClaudeCodeWritePayload, ClaudeCodeWriter,
};
use berth_core::agents::AgentAdapter;
use berth_core::environment::HostEnvironment;
use berth_core::migration::{
    BackupKind, DestinationAccess, DestinationWriter, PreparedWrite, WriterInput,
};
use berth_core::models::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

const MAIN_SESSION_ID: &str = "11111111-1111-4111-8111-111111111111";
const SUBAGENT_ID: &str = "agent-aaaa1111bbbb2222";
const PROJECT_PATH: &str = "/Users/test/my-app";
const ENCODED_PROJECT: &str = "-Users-test-my-app";

const MAIN_LINES: &[&str] = &[
    r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-01-01T10:00:00.000Z","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    r#"{"parentUuid":null,"isSidechain":false,"type":"user","message":{"role":"user","content":"Build the importer"},"uuid":"u1","timestamp":"2026-01-01T10:00:01.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111","version":"2.1.0","gitBranch":"main"}"#,
    r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-test","role":"assistant","content":[{"type":"thinking","thinking":"Plan the work"}],"usage":{"input_tokens":5}},"uuid":"a1","timestamp":"2026-01-01T10:00:02.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-test","role":"assistant","content":[{"type":"text","text":"Sure, listing files."}]},"uuid":"a2","timestamp":"2026-01-01T10:00:03.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-test","role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"ls"}}]},"uuid":"a3","timestamp":"2026-01-01T10:00:04.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":[{"type":"text","text":"file.txt"}],"is_error":false}]},"uuid":"u2","timestamp":"2026-01-01T10:00:05.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111","toolUseResult":{"stdout":"file.txt"}}"#,
    r#"{"type":"custom-title","customTitle":"Importer work","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    r#"{"type":"user", this line is broken"#,
    r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-test","role":"assistant","content":[{"type":"text","text":"Done."}]},"uuid":"a4","timestamp":"2026-01-01T10:00:06.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
];

const SUBAGENT_LINES: &[&str] = &[
    r#"{"parentUuid":null,"isSidechain":true,"type":"user","message":{"role":"user","content":"Find the API docs"},"uuid":"s1","timestamp":"2026-01-01T10:01:00.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111","agentId":"aaaa1111bbbb2222"}"#,
    r#"{"type":"assistant","message":{"id":"sm1","model":"claude-haiku-test","role":"assistant","content":[{"type":"text","text":"Found them."}]},"uuid":"s2","timestamp":"2026-01-01T10:01:05.000Z","cwd":"/Users/test/my-app","sessionId":"11111111-1111-4111-8111-111111111111","agentId":"aaaa1111bbbb2222"}"#,
];

fn env_for(home: &Path) -> HostEnvironment {
    HostEnvironment::isolated(home.to_path_buf())
}

fn write_lines(path: &Path, lines: &[&str]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, format!("{}\n", lines.join("\n"))).expect("write lines");
}

fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new().append(true).open(path).expect("open for append");
    file.write_all(text.as_bytes()).expect("append");
}

fn make_claude_project(home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let projects = home.join(".claude/projects");
    let project = projects.join(ENCODED_PROJECT);
    let session_dir = project.join(MAIN_SESSION_ID);
    let subagents = session_dir.join("subagents");
    fs::create_dir_all(&subagents).expect("create fixture dirs");

    let main = project.join(format!("{MAIN_SESSION_ID}.jsonl"));
    write_lines(&main, MAIN_LINES);

    let subagent = subagents.join(format!("{SUBAGENT_ID}.jsonl"));
    write_lines(&subagent, SUBAGENT_LINES);
    fs::write(
        subagents.join(format!("{SUBAGENT_ID}.meta.json")),
        r#"{"agentType":"general-purpose","description":"Research the API"}"#,
    )
    .expect("write meta");

    (projects, main, subagent)
}

fn discover_and_scan(env: &HostEnvironment) -> (AgentInstallation, ScanOutcome) {
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let installation = adapter.discover(env, &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    let outcome = adapter
        .scan(env, &installation, &[], None)
        .expect("scan should succeed");
    (installation, outcome)
}

fn main_session(outcome: &ScanOutcome) -> &SessionSummary {
    outcome
        .sessions
        .iter()
        .find(|session| !session.is_subagent)
        .expect("main session")
}

fn subagent_session(outcome: &ScanOutcome) -> &SessionSummary {
    outcome
        .sessions
        .iter()
        .find(|session| session.is_subagent)
        .expect("subagent session")
}

fn metadata_u64(session: &SessionSummary, key: &str) -> Option<u64> {
    session.metadata.get(key).and_then(Value::as_u64)
}

fn metadata_bool(session: &SessionSummary, key: &str) -> Option<bool> {
    session.metadata.get(key).and_then(Value::as_bool)
}

fn metadata_str<'a>(session: &'a SessionSummary, key: &str) -> Option<&'a str> {
    session.metadata.get(key).and_then(Value::as_str)
}

fn all_messages(adapter: &dyn AgentAdapter, session: &SessionSummary) -> Vec<Message> {
    let mut messages = Vec::new();
    let mut offset = 0usize;
    loop {
        let page = adapter.page(session, offset, 500).expect("page");
        messages.extend(page.messages);
        match page.next_offset {
            Some(next) => offset = next,
            None => break,
        }
    }
    messages
}

#[test]
fn discovers_main_session_and_subagent_with_relationship() {
    let home = tempdir().expect("tempdir");
    make_claude_project(home.path());
    let env = env_for(home.path());
    let installation = ClaudeCodeAdapter::new(env.clone()).discover(&env, &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(
        installation.store_path.as_deref(),
        Some(home.path().join(".claude/projects").to_string_lossy().as_ref())
    );

    let outcome = ClaudeCodeAdapter::new(env.clone())
        .scan(&env, &installation, &[], None)
        .expect("scan");
    assert_eq!(outcome.sessions.len(), 2);

    let main = main_session(&outcome);
    assert_eq!(main.id, format!("claude-code:{ENCODED_PROJECT}/{MAIN_SESSION_ID}"));
    assert_eq!(main.project_path, PROJECT_PATH, "cwd comes from the record");
    assert_eq!(main.title, "Importer work", "custom title wins over first prompt");
    assert_eq!(main.message_count, 4, "assistant records sharing message.id group");
    assert_eq!(main.tool_call_count, 1);
    assert_eq!(main.model.as_deref(), Some("claude-opus-test"));
    assert_eq!(metadata_u64(main, "malformedLines"), Some(1));
    assert_eq!(metadata_u64(main, "userPromptCount"), Some(1));
    assert_eq!(metadata_bool(main, "projectPathInferred"), Some(false));
    assert_eq!(metadata_str(main, "encodedProjectDirectory"), Some(ENCODED_PROJECT));

    let child = subagent_session(&outcome);
    assert_eq!(child.original_id, SUBAGENT_ID);
    assert_eq!(child.parent_session_id.as_deref(), Some(main.id.as_str()));
    assert_eq!(child.title, "Find the API docs");
    assert_eq!(child.subagent_type.as_deref(), Some("general-purpose"));
    assert_eq!(child.message_count, 2);

    assert_eq!(outcome.projects.len(), 1);
    let project = &outcome.projects[0];
    assert_eq!(project.session_count, 1);
    assert_eq!(project.subagent_count, 1);
    assert_eq!(project.path, PROJECT_PATH);
    assert_eq!(project.name, "my-app");
    assert_eq!(project.agents, vec![AgentKind::ClaudeCode]);
}

#[test]
fn second_scan_reuses_unchanged_files() {
    let home = tempdir().expect("tempdir");
    make_claude_project(home.path());
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let first = adapter.scan(&env, &installation, &[], None).expect("first scan");
    let second = adapter
        .scan(&env, &installation, &first.source_states, None)
        .expect("second scan");
    assert_eq!(second.files_scanned, 0);
    assert_eq!(second.files_reused, 2);
    let mut first_counts: Vec<usize> = first.sessions.iter().map(|s| s.message_count).collect();
    let mut second_counts: Vec<usize> = second.sessions.iter().map(|s| s.message_count).collect();
    first_counts.sort();
    second_counts.sort();
    assert_eq!(first_counts, second_counts);
}

#[test]
fn appended_records_resume_from_last_complete_line() {
    let home = tempdir().expect("tempdir");
    let (_, main_path, _) = make_claude_project(home.path());
    append(
        &main_path,
        r#"{"type":"user","message":{"role":"user","content":"partial"#,
    );
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());

    let first = adapter.scan(&env, &installation, &[], None).expect("first scan");
    assert_eq!(main_session(&first).message_count, 4, "partial tail not counted");

    append(
        &main_path,
        r#""},"uuid":"u9","timestamp":"2026-01-01T10:00:09.000Z","sessionId":"x"}"#,
    );
    append(&main_path, "\n");
    append(
        &main_path,
        r#"{"type":"assistant","message":{"id":"m9","role":"assistant","content":[{"type":"text","text":"ok"}]},"uuid":"a9"}"#,
    );
    append(&main_path, "\n");

    let second = adapter
        .scan(&env, &installation, &first.source_states, None)
        .expect("second scan");
    assert_eq!(main_session(&second).message_count, 6);
    assert_eq!(second.files_scanned, 1, "only the grown main transcript is re-read");
    assert_eq!(second.files_reused, 1);
    assert_eq!(metadata_u64(main_session(&second), "malformedLines"), Some(1));
}

#[test]
fn ignores_journal_and_tool_results_directories() {
    let home = tempdir().expect("tempdir");
    let (_, main_path, _) = make_claude_project(home.path());
    let project_dir = main_path.parent().expect("project dir");
    write_lines(&project_dir.join("journal.jsonl"), &[r#"{"type":"started","key":"k"}"#]);
    let tool_results = project_dir.join(MAIN_SESSION_ID).join("tool-results");
    fs::create_dir_all(&tool_results).expect("tool results dir");
    fs::write(tool_results.join("b.txt"), "blob").expect("blob");

    let env = env_for(home.path());
    let (_, outcome) = discover_and_scan(&env);
    assert_eq!(outcome.sessions.len(), 2);
    assert!(!outcome.sessions.iter().any(|session| session.original_id == "journal"));
    let main = main_session(&outcome);
    let sidecars = main.metadata.get("sidecarFiles").and_then(Value::as_array).expect("sidecars");
    assert!(sidecars.iter().any(|value| value.as_str() == Some("tool-results")));
}

#[test]
fn applies_latest_relocated_cwd_from_tail_and_ignores_drifting_cwd() {
    let home = tempdir().expect("tempdir");
    let (_, main_path, _) = make_claude_project(home.path());
    append(
        &main_path,
        r#"{"type":"relocated","relocatedCwd":"/Users/test/moved-app","sessionId":"11111111-1111-4111-8111-111111111111"}"#,
    );
    append(&main_path, "\n");
    append(
        &main_path,
        r#"{"type":"assistant","message":{"id":"m3","role":"assistant","content":[{"type":"text","text":"after cd"}]},"cwd":"/Users/test/moved-app/subdir","uuid":"a5"}"#,
    );
    append(&main_path, "\n");
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let main = main_session(&outcome);
    assert_eq!(main.project_path, "/Users/test/moved-app");
    assert_eq!(metadata_bool(main, "projectPathInferred"), Some(false));

    let reused = adapter
        .scan(&env, &installation, &outcome.source_states, None)
        .expect("reuse scan");
    let reused_main = main_session(&reused);
    assert_eq!(reused_main.project_path, "/Users/test/moved-app");
    assert_eq!(reused.files_reused, 2);

    let drift_home = tempdir().expect("tempdir");
    let (_, drift_main, _) = make_claude_project(drift_home.path());
    append(
        &drift_main,
        r#"{"type":"assistant","message":{"id":"m3","role":"assistant","content":[{"type":"text","text":"still here"}]},"cwd":"/Users/test/my-app/subdir","uuid":"a5"}"#,
    );
    append(&drift_main, "\n");
    let drift_env = env_for(drift_home.path());
    let (_, drift_outcome) = discover_and_scan(&drift_env);
    assert_eq!(main_session(&drift_outcome).project_path, PROJECT_PATH);
}

#[test]
fn title_prefers_custom_title_then_user_text_then_ai_title_then_folder() {
    let home = tempdir().expect("tempdir");
    let (_, main_path, _) = make_claude_project(home.path());
    let folder = main_path.parent().expect("project dir");

    let ai_only = folder.join("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa.jsonl");
    write_lines(
        &ai_only,
        &[
            r#"{"type":"ai-title","aiTitle":"Generated title","cwd":"/Users/test/my-app"}"#,
            r#"{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"Hello"}]},"cwd":"/Users/test/my-app"}"#,
        ],
    );

    let command_then_prompt = folder.join("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb.jsonl");
    write_lines(
        &command_then_prompt,
        &[
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>Caveat: The messages below were generated by the user while running local commands.</local-command-caveat>"},"cwd":"/Users/test/my-app"}"#,
            r#"{"type":"user","message":{"role":"user","content":"<command-name>/clear</command-name>\n<command-message>clear</command-message>"},"cwd":"/Users/test/my-app"}"#,
            r#"{"type":"user","message":{"role":"user","content":"Fix the login redirect"},"cwd":"/Users/test/my-app"}"#,
            r#"{"type":"ai-title","aiTitle":"Should not win"}"#,
        ],
    );

    let renamed = folder.join("cccccccc-cccc-4ccc-8ccc-cccccccccccc.jsonl");
    write_lines(
        &renamed,
        &[
            r#"{"type":"custom-title","customTitle":"Inherited title"}"#,
            r#"{"type":"user","message":{"role":"user","content":"Original prompt"},"cwd":"/Users/test/my-app"}"#,
            r#"{"type":"ai-title","aiTitle":"Generated title"}"#,
            r#"{"type":"custom-title","customTitle":"Renamed title"}"#,
        ],
    );

    let unnamed = folder.join("dddddddd-dddd-4ddd-8ddd-dddddddddddd.jsonl");
    write_lines(
        &unnamed,
        &[
            r#"{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"Hello"}]},"cwd":"/Users/test/my-app"}"#,
        ],
    );

    let env = env_for(home.path());
    let (_, outcome) = discover_and_scan(&env);
    let title_for = |id: &str| {
        outcome
            .sessions
            .iter()
            .find(|session| session.original_id == id)
            .map(|session| session.title.as_str())
    };
    assert_eq!(title_for("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"), Some("Generated title"));
    assert_eq!(title_for("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb"), Some("Fix the login redirect"));
    assert_eq!(title_for("cccccccc-cccc-4ccc-8ccc-cccccccccccc"), Some("Renamed title"));
    assert_eq!(title_for("dddddddd-dddd-4ddd-8ddd-dddddddddddd"), Some("my-app"));
}

#[test]
fn session_ids_are_scoped_by_project_directory_and_subagent_parent() {
    let home = tempdir().expect("tempdir");
    make_claude_project(home.path());
    let worktree = home.path().join(".claude/projects/-Users-test-my-app--claude-worktrees-x");
    fs::create_dir_all(&worktree).expect("worktree dir");
    write_lines(&worktree.join(format!("{MAIN_SESSION_ID}.jsonl")), MAIN_LINES);

    let env = env_for(home.path());
    let (_, outcome) = discover_and_scan(&env);
    let ids: BTreeSet<&str> = outcome.sessions.iter().map(|session| session.id.as_str()).collect();
    assert_eq!(ids.len(), outcome.sessions.len(), "every session id is unique");
    assert_eq!(
        outcome
            .sessions
            .iter()
            .filter(|session| session.original_id == MAIN_SESSION_ID)
            .count(),
        2
    );

    let forked_parent = home
        .path()
        .join(".claude/projects")
        .join(ENCODED_PROJECT)
        .join("22222222-2222-4222-8222-222222222222/subagents");
    fs::create_dir_all(&forked_parent).expect("forked parent");
    write_lines(&forked_parent.join(format!("{SUBAGENT_ID}.jsonl")), SUBAGENT_LINES);
    let (_, outcome) = discover_and_scan(&env);
    let children: Vec<&SessionSummary> = outcome
        .sessions
        .iter()
        .filter(|session| session.original_id == SUBAGENT_ID)
        .collect();
    assert_eq!(children.len(), 2);
    let parents: BTreeSet<Option<&str>> = children
        .iter()
        .map(|session| session.parent_session_id.as_deref())
        .collect();
    assert_eq!(parents.len(), 2, "each copy links to its own parent");
}

#[test]
fn subagents_group_with_parent_project_and_keep_working_directory() {
    let home = tempdir().expect("tempdir");
    let (_, _, subagent) = make_claude_project(home.path());
    let deeper: Vec<String> = SUBAGENT_LINES
        .iter()
        .map(|line| line.replace(PROJECT_PATH, "/Users/test/my-app/apps/api"))
        .collect();
    let deeper_refs: Vec<&str> = deeper.iter().map(String::as_str).collect();
    write_lines(&subagent, &deeper_refs);

    let env = env_for(home.path());
    let (_, outcome) = discover_and_scan(&env);
    let child = subagent_session(&outcome);
    assert_eq!(child.project_path, PROJECT_PATH);
    assert_eq!(
        metadata_str(child, "agentWorkingDirectory"),
        Some("/Users/test/my-app/apps/api")
    );
}

#[test]
fn pages_messages_with_grouping_tool_results_and_issues() {
    let home = tempdir().expect("tempdir");
    make_claude_project(home.path());
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, outcome) = discover_and_scan(&env);
    let main = main_session(&outcome).clone();
    let child = subagent_session(&outcome).clone();

    let first = adapter.page(&main, 0, 2).expect("first page");
    assert_eq!(first.messages.len(), 2);
    assert_eq!(first.next_offset, Some(2));
    assert_eq!(first.messages[0].role, MessageRole::User);
    assert_eq!(first.messages[1].role, MessageRole::Assistant);
    let assistant_parts = &first.messages[1].content_parts;
    assert_eq!(assistant_parts.len(), 3, "thinking, text and tool_use from three records");
    assert!(assistant_parts.iter().any(|part| matches!(part, ContentPart::Reasoning { .. })));
    assert!(assistant_parts.iter().any(|part| matches!(part, ContentPart::ToolCall { .. })));

    let second = adapter.page(&main, 2, 10).expect("second page");
    assert_eq!(second.next_offset, None);
    let ordinals: Vec<usize> = second.messages.iter().map(|message| message.ordinal).collect();
    assert_eq!(ordinals, vec![2, 3]);
    let tool_result = second.messages[0]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result.clone()),
            _ => None,
        })
        .expect("tool result");
    assert_eq!(tool_result.call_id.as_deref(), Some("toolu_1"));
    assert_eq!(tool_result.output, "file.txt");
    assert_eq!(second.issues.len(), 1, "malformed line reported, not silently skipped");
    assert_eq!(second.issues[0].kind, "malformed-jsonl");

    let page = adapter.page(&main, 0, 1).expect("metadata page");
    let metadata = &page.messages[0].metadata;
    assert_eq!(metadata.get("gitBranch").and_then(Value::as_str), Some("main"));
    assert_eq!(metadata.get("version").and_then(Value::as_str), Some("2.1.0"));

    let child_page = adapter.page(&child, 0, 5).expect("child page");
    assert_eq!(child_page.messages.len(), 2);
    assert_eq!(
        child_page.messages.last().and_then(|message| message.model.as_deref()),
        Some("claude-haiku-test")
    );

    let tool_page = adapter.page(&main, 1, 1).expect("tool page");
    let call = tool_page.messages[0]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call.clone()),
            _ => None,
        })
        .expect("tool call");
    assert_eq!(call.name, "Bash");
    assert_eq!(call.input.get("command").and_then(Value::as_str), Some("ls"));
}

#[test]
fn parser_skips_sidechains_on_main_and_keeps_meta_records() {
    let home = tempdir().expect("tempdir");
    let (_, main_path, _) = make_claude_project(home.path());
    append(
        &main_path,
        r#"{"type":"user","isSidechain":true,"agentId":"aaaa1111bbbb2222","message":{"role":"user","content":"Sidechain copy"},"uuid":"sc1"}"#,
    );
    append(&main_path, "\n");
    append(
        &main_path,
        r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Injected notice"},"uuid":"meta1"}"#,
    );
    append(&main_path, "\n");
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, outcome) = discover_and_scan(&env);
    let main = main_session(&outcome).clone();
    let child = subagent_session(&outcome).clone();
    let page = adapter.page(&main, 0, 20).expect("page");
    let texts: Vec<&str> = page
        .messages
        .iter()
        .flat_map(|message| message.content_parts.iter())
        .filter_map(|part| match part {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(!texts.contains(&"Sidechain copy"));
    assert!(texts.contains(&"Injected notice"));
    let meta = page
        .messages
        .iter()
        .find(|message| {
            message.content_parts.iter().any(
                |part| matches!(part, ContentPart::Text { text } if text == "Injected notice"),
            )
        })
        .expect("meta message");
    assert_eq!(meta.metadata.get("isMeta").and_then(Value::as_bool), Some(true));
    assert_eq!(main.title, "Importer work");

    let child_page = adapter.page(&child, 0, 5).expect("child page");
    assert_eq!(child_page.messages.len(), 2);
    assert_eq!(child.message_count, 2);
}

#[test]
fn missing_source_page_reports_issue_and_missing_fingerprint_errors() {
    let env = HostEnvironment::isolated("/tmp");
    let adapter = ClaudeCodeAdapter::new(env);
    let mut session = SessionSummary::new(
        AgentKind::ClaudeCode,
        "missing".into(),
        "p".into(),
        PROJECT_PATH.into(),
        "Missing".into(),
    );
    session.source_path = Some("/definitely/does/not/exist.jsonl".into());
    let page = adapter.page(&session, 0, 10).expect("missing page");
    assert!(page.messages.is_empty());
    assert_eq!(page.next_offset, None);
    assert_eq!(page.issues.len(), 1);
    assert_eq!(page.issues[0].kind, "missing-source");
    assert!(adapter.fingerprint(&session).is_err());

    session.source_path = None;
    let page = adapter.page(&session, 0, 10).expect("no source page");
    assert!(page.messages.is_empty());
    assert!(page.issues.is_empty());
    assert_eq!(adapter.fingerprint(&session).expect("no source fingerprint"), None);
}

#[test]
fn discovery_honors_overrides_and_environment_variables() {
    let home = tempdir().expect("tempdir");
    let empty_env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(empty_env.clone());
    let missing = adapter.discover(&empty_env, &PathOverrides::default());
    assert_eq!(missing.status, InstallationStatus::NotFound);
    assert!(missing.detail.contains("No projects directory found. Checked:"));
    assert_eq!(missing.location_source, LocationSource::DefaultLocation);

    make_claude_project(home.path());
    let default_install = adapter.discover(&empty_env, &PathOverrides::default());
    assert_eq!(default_install.status, InstallationStatus::Available);
    assert_eq!(default_install.location_source, LocationSource::DefaultLocation);
    assert_eq!(default_install.project_count, 1);

    let alt = tempdir().expect("alt");
    fs::create_dir_all(alt.path().join("projects/proj")).expect("alt projects");
    let mut variables = BTreeMap::new();
    variables.insert("CLAUDE_CONFIG_DIR".into(), alt.path().to_string_lossy().into_owned());
    let env_with_config = HostEnvironment::new(home.path().to_path_buf(), variables.clone());
    let config_install = adapter.discover(&env_with_config, &PathOverrides::default());
    assert_eq!(config_install.location_source, LocationSource::Environment);
    assert_eq!(
        config_install.root_path.as_deref(),
        Some(alt.path().to_string_lossy().as_ref())
    );
    assert_eq!(config_install.project_count, 1);

    let mut variables_home = BTreeMap::new();
    variables_home.insert("CLAUDE_CODE_HOME".into(), alt.path().to_string_lossy().into_owned());
    let env_with_home = HostEnvironment::new(home.path().to_path_buf(), variables_home);
    let home_install = adapter.discover(&env_with_home, &PathOverrides::default());
    assert_eq!(home_install.location_source, LocationSource::Environment);
    assert_eq!(
        home_install.store_path.as_deref(),
        Some(alt.path().join("projects").to_string_lossy().as_ref())
    );

    let override_dir = tempdir().expect("override");
    fs::create_dir_all(override_dir.path().join("projects/p")).expect("override projects");
    let overrides = PathOverrides {
        claude_code_root: Some(format!("  {}  ", override_dir.path().display())),
        ..PathOverrides::default()
    };
    let override_install = adapter.discover(&env_with_config, &overrides);
    assert_eq!(override_install.location_source, LocationSource::Override);
    assert_eq!(
        override_install.root_path.as_deref(),
        Some(override_dir.path().to_string_lossy().as_ref())
    );
}

#[cfg(unix)]
#[test]
fn discovery_reports_unreadable_projects_directory() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempdir().expect("tempdir");
    let (projects, _, _) = make_claude_project(home.path());
    fs::set_permissions(&projects, fs::Permissions::from_mode(0o000)).expect("chmod 000");
    let env = env_for(home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    fs::set_permissions(&projects, fs::Permissions::from_mode(0o755)).expect("restore permissions");
    match &installation.status {
        InstallationStatus::Unreadable { reason } => assert_eq!(reason, "Permission denied"),
        other => panic!("expected unreadable, got {other:?}"),
    }
}

#[test]
fn destination_writer_status_integrity_and_backup_kind() {
    let destination = ClaudeCodeDestination::new();
    let missing = tempdir().expect("temp").path().join("berth-missing");
    let status = destination.writer_status(&missing).expect("status");
    assert!(!status.is_ready);
    assert_eq!(status.writer_version, "claude-1");

    let home = tempdir().expect("temp");
    let status = destination.writer_status(home.path()).expect("status");
    assert!(status.is_ready);
    assert_eq!(destination.integrity_check(home.path()).expect("integrity"), "ok");
    match destination.backup_kind(home.path()) {
        BackupKind::Files { root, index_files } => {
            assert_eq!(root, home.path());
            assert!(index_files.is_empty());
        }
        BackupKind::Sqlite(_) => panic!("Claude Code destination backups are file-based"),
    }
    assert_eq!(
        destination.integrity_check(&missing).expect("missing integrity"),
        "missing"
    );
    let file_temp = tempdir().expect("file temp");
    let file = file_temp.path().join("not-a-dir");
    fs::write(&file, "x").expect("file");
    assert!(!destination.writer_status(&file).expect("file status").is_ready);
}

#[test]
fn writer_round_trips_main_and_subagent_without_touching_source() {
    let source_home = tempdir().expect("source temp");
    let (_, main_path, subagent_path) = make_claude_project(source_home.path());
    let main_before = fs::read(&main_path).expect("main bytes");
    let sub_before = fs::read(&subagent_path).expect("sub bytes");
    let main_sha = berth_core::util::sha256_file(&main_path).expect("main sha");
    let sub_sha = berth_core::util::sha256_file(&subagent_path).expect("sub sha");

    let env = env_for(source_home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, scanned) = discover_and_scan(&env);
    let main = main_session(&scanned).clone();
    let child = subagent_session(&scanned).clone();
    let main_messages = all_messages(&adapter, &main);
    let child_messages = all_messages(&adapter, &child);

    let destination_home = tempdir().expect("destination temp");
    let writer = ClaudeCodeWriter::new();
    let access = ClaudeCodeDestination::new();
    let parent_target = access.target_session_id(main.agent, &main.original_id);
    let prepared = writer
        .prepare(
            &[
                WriterInput { session: main.clone(), messages: main_messages, parent_target_id: None },
                WriterInput { session: child.clone(), messages: child_messages, parent_target_id: Some(parent_target.clone()) },
            ],
            destination_home.path(),
            &BTreeSet::new(),
        )
        .expect("prepare");

    assert!(!destination_home.path().join("projects").exists(), "prepare stays in memory");
    assert_eq!(prepared.counts.sessions, 2);
    assert_eq!(prepared.counts.projects, 1);
    assert_eq!(prepared.target_id_by_origin.get(&main.original_id), Some(&parent_target));
    assert_eq!(prepared.target_id_by_origin.get(&child.original_id), Some(&child.original_id));
    let payload = prepared
        .payload
        .downcast_ref::<ClaudeCodeWritePayload>()
        .expect("payload type");
    assert_eq!(payload.files.len(), 2);
    assert!(payload.files.iter().all(|file| !file.jsonl.is_empty()));
    assert!(payload
        .files
        .iter()
        .any(|file| file.jsonl.contains("\"type\":\"berth\"")));

    let receipt = writer.apply(&prepared, destination_home.path()).expect("apply");
    assert_eq!(receipt.created_paths.len(), 2);
    assert!(receipt.created_paths.iter().all(|path| Path::new(path).exists()));

    let main_file = destination_home
        .path()
        .join("projects")
        .join(ENCODED_PROJECT)
        .join(format!("{parent_target}.jsonl"));
    let child_file = destination_home
        .path()
        .join("projects")
        .join(ENCODED_PROJECT)
        .join(&parent_target)
        .join("subagents")
        .join(format!("{}.jsonl", child.original_id));
    assert!(main_file.exists());
    assert!(child_file.exists());

    let text = fs::read_to_string(&main_file).expect("written main");
    let first_line = text.lines().next().expect("first line");
    let first_record: Value = serde_json::from_str(first_line).expect("first record JSON");
    assert_eq!(first_record.get("type").and_then(Value::as_str), Some("berth"));
    let origin = first_record
        .get("berth_origin")
        .and_then(Value::as_object)
        .expect("origin marker");
    assert_eq!(origin.get("id").and_then(Value::as_str), Some(main.original_id.as_str()));
    assert_eq!(origin.get("agent").and_then(Value::as_str), Some("claude-code"));

    let origins = access.origin_map(destination_home.path()).expect("origin map");
    let origin_ids: BTreeSet<&str> = origins.iter().map(|record| record.origin_id.as_str()).collect();
    assert_eq!(
        origin_ids,
        BTreeSet::from([main.original_id.as_str(), child.original_id.as_str()])
    );
    let main_origin = origins
        .iter()
        .find(|record| record.origin_id == main.original_id)
        .expect("main origin");
    assert_eq!(main_origin.target_session_id, parent_target);
    assert_eq!(main_origin.title, "Importer work");
    let child_origin = origins
        .iter()
        .find(|record| record.origin_id == child.original_id)
        .expect("child origin");
    assert_eq!(child_origin.target_session_id, child.original_id);
    assert_eq!(child_origin.parent_target_session_id.as_deref(), Some(parent_target.as_str()));
    assert_eq!(child_origin.origin_parent_id.as_deref(), Some(main.original_id.as_str()));

    let ids = access.session_ids(destination_home.path()).expect("session ids");
    assert_eq!(
        ids,
        BTreeSet::from([parent_target.clone(), child.original_id.clone()])
    );
    let main_counts = access
        .counts(&parent_target, destination_home.path())
        .expect("counts");
    assert_eq!(main_counts.user_prompts, 1);
    assert_eq!(main_counts.tool_calls, 1);
    assert!(main_counts.messages > 0);
    let missing_counts = access
        .counts("does-not-exist", destination_home.path())
        .expect("missing counts");
    assert_eq!(missing_counts, berth_core::migration::DestinationCounts::default());
    assert_eq!(
        access.existing_project_ids(destination_home.path()).expect("projects"),
        BTreeSet::from([ENCODED_PROJECT.to_string()])
    );

    let mut destination_installation = AgentInstallation::new(AgentKind::ClaudeCode);
    destination_installation.root_path = Some(destination_home.path().to_string_lossy().into_owned());
    destination_installation.store_path = Some(
        destination_home
            .path()
            .join("projects")
            .to_string_lossy()
            .into_owned(),
    );
    destination_installation.status = InstallationStatus::Available;
    let destination_scan = adapter
        .scan(&env, &destination_installation, &[], None)
        .expect("destination scan");
    assert_eq!(destination_scan.sessions.len(), 2);
    let written_main = main_session(&destination_scan).clone();
    assert_eq!(written_main.original_id, parent_target);
    assert_eq!(written_main.project_path, PROJECT_PATH);
    assert_eq!(written_main.tool_call_count, 1);
    let written_child = subagent_session(&destination_scan).clone();
    assert_eq!(written_child.original_id, child.original_id);
    assert_eq!(written_child.parent_session_id.as_deref(), Some(written_main.id.as_str()));

    let written_page = adapter.page(&written_main, 0, 20).expect("written page");
    assert_eq!(written_page.messages.first().map(|message| message.role), Some(MessageRole::User));
    assert!(written_page.messages.iter().any(|message| {
        message.content_parts.iter().any(
            |part| matches!(part, ContentPart::Text { text } if text.contains("Build the importer")),
        )
    }));
    assert!(written_page.messages.iter().any(|message| {
        message.content_parts.iter().any(
            |part| matches!(part, ContentPart::ToolCall { call } if call.name == "Bash"),
        )
    }));

    assert_eq!(berth_core::util::sha256_file(&main_path).expect("main sha"), main_sha);
    assert_eq!(berth_core::util::sha256_file(&subagent_path).expect("sub sha"), sub_sha);
    assert_eq!(fs::read(&main_path).expect("main bytes"), main_before);
    assert_eq!(fs::read(&subagent_path).expect("sub bytes"), sub_before);
}

#[test]
fn writer_never_overwrites_existing_transcript() {
    let source_home = tempdir().expect("source temp");
    make_claude_project(source_home.path());
    let env = env_for(source_home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, scanned) = discover_and_scan(&env);
    let main = main_session(&scanned).clone();
    let messages = all_messages(&adapter, &main);

    let destination_home = tempdir().expect("destination temp");
    let writer = ClaudeCodeWriter::new();
    let access = ClaudeCodeDestination::new();
    let target_id = access.target_session_id(main.agent, &main.original_id);
    let project_dir = destination_home.path().join("projects").join(ENCODED_PROJECT);
    fs::create_dir_all(&project_dir).expect("project dir");
    let existing = project_dir.join(format!("{target_id}.jsonl"));
    let sentinel = "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"keep me\"}}\n";
    fs::write(&existing, sentinel).expect("sentinel");

    let prepared = writer
        .prepare(
            &[WriterInput { session: main, messages, parent_target_id: None }],
            destination_home.path(),
            &BTreeSet::from([ENCODED_PROJECT.to_string()]),
        )
        .expect("prepare");
    assert!(writer.apply(&prepared, destination_home.path()).is_err());
    assert_eq!(fs::read_to_string(&existing).expect("existing"), sentinel);
}

#[test]
fn failed_apply_removes_files_created_in_that_run() {
    let source_home = tempdir().expect("source temp");
    make_claude_project(source_home.path());
    let env = env_for(source_home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, scanned) = discover_and_scan(&env);
    let main = main_session(&scanned).clone();
    let child = subagent_session(&scanned).clone();
    let main_messages = all_messages(&adapter, &main);
    let child_messages = all_messages(&adapter, &child);

    let destination_home = tempdir().expect("destination temp");
    let writer = ClaudeCodeWriter::new();
    let access = ClaudeCodeDestination::new();
    let parent_target = access.target_session_id(main.agent, &main.original_id);
    let child_path = destination_home
        .path()
        .join("projects")
        .join(ENCODED_PROJECT)
        .join(&parent_target)
        .join("subagents")
        .join(format!("{}.jsonl", child.original_id));
    fs::create_dir_all(child_path.parent().expect("child parent")).expect("child dir");
    fs::write(&child_path, "existing-child\n").expect("existing child");

    let prepared = writer
        .prepare(
            &[
                WriterInput { session: main, messages: main_messages, parent_target_id: None },
                WriterInput { session: child, messages: child_messages, parent_target_id: Some(parent_target.clone()) },
            ],
            destination_home.path(),
            &BTreeSet::new(),
        )
        .expect("prepare");
    assert!(writer.apply(&prepared, destination_home.path()).is_err());

    let main_path = destination_home
        .path()
        .join("projects")
        .join(ENCODED_PROJECT)
        .join(format!("{parent_target}.jsonl"));
    assert!(!main_path.exists(), "main file created in failed apply must be removed");
    assert_eq!(fs::read_to_string(&child_path).expect("child"), "existing-child\n");
}

#[test]
fn writer_rejects_missing_destination_and_bad_payload() {
    let source_home = tempdir().expect("source temp");
    make_claude_project(source_home.path());
    let env = env_for(source_home.path());
    let adapter = ClaudeCodeAdapter::new(env.clone());
    let (_, scanned) = discover_and_scan(&env);
    let main = main_session(&scanned).clone();
    let messages = all_messages(&adapter, &main);

    let writer = ClaudeCodeWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput { session: main, messages, parent_target_id: None }],
            Path::new("/tmp/unused"),
            &BTreeSet::new(),
        )
        .expect("prepare");
    let missing = tempdir().expect("temp").path().join("missing-destination");
    assert!(writer.apply(&prepared, &missing).is_err());
}

#[test]
fn state_signature_is_stable_and_changes_when_destination_changes() {
    let destination = tempdir().expect("temp");
    let access = ClaudeCodeDestination::new();
    let empty = access.state_signature(destination.path()).expect("signature");
    assert_eq!(empty, berth_core::util::sha256_string(""));
    fs::create_dir_all(destination.path().join("projects/p")).expect("project");
    fs::write(destination.path().join("projects/p/a.jsonl"), "{}\n").expect("file");
    let with_file = access.state_signature(destination.path()).expect("signature");
    assert_ne!(empty, with_file);
    let again = access.state_signature(destination.path()).expect("signature");
    assert_eq!(with_file, again);
}

// Local helper to cover the writer's payload rejection without depending on another agent.
trait PreparedWriteTestExt {
    fn for_test_payload() -> PreparedWrite;
}

impl PreparedWriteTestExt for PreparedWrite {
    fn for_test_payload() -> PreparedWrite {
        PreparedWrite {
            counts: LegacyCounts::default(),
            skipped: BTreeMap::new(),
            target_id_by_origin: BTreeMap::new(),
            payload: Box::new(42usize),
        }
    }
}

#[test]
fn writer_apply_rejects_payload_of_wrong_type() {
    let writer = ClaudeCodeWriter::new();
    let destination = tempdir().expect("temp");
    let prepared = PreparedWrite::for_test_payload();
    assert!(writer.apply(&prepared, destination.path()).is_err());
}
