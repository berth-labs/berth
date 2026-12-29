use rusqlite::Connection;
use berth_core::agents::codex::{CodexAdapter, CodexDestination, CodexWriter};
use berth_core::agents::AgentAdapter;
use berth_core::environment::HostEnvironment;
use berth_core::migration::{
    BackupKind, DestinationAccess, DestinationWriter, WriterInput,
};
use berth_core::models::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SESSION_ID: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const PROJECT_PATH: &str = "/Users/test/codex-app";

fn write_lines(path: &Path, lines: &[String]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create fixture dir");
    }
    let body = format!("{}\n", lines.join("\n"));
    std::fs::write(path, body).expect("write fixture");
}

fn environment(home: &Path) -> HostEnvironment {
    HostEnvironment::isolated(home)
}

fn rollout_lines(arguments_as_object: bool) -> Vec<String> {
    let arguments = if arguments_as_object {
        r#"{"command":"ls"}"#.to_string()
    } else {
        r#""{\"command\":\"ls\"}""#.to_string()
    };
    vec![
        r#"{"timestamp":"2026-01-15T10:00:00.000Z","type":"session_meta","payload":{"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","timestamp":"2026-01-15T10:00:00.000Z","cwd":"/Users/test/codex-app","originator":"cli","cli_version":"0.1.0","source":"cli","model_provider":"test-provider"}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Build the importer"}]}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:02.000Z","type":"response_item","payload":{"type":"reasoning","summary":[{"type":"summary_text","text":"Plan the work"}]}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:03.000Z","type":"event_msg","payload":{"type":"agent_message","message":"Listing files."}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:04.000Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Listing files."}]}}"#.to_string(),
        format!(
            r#"{{"timestamp":"2026-01-15T10:00:05.000Z","type":"response_item","payload":{{"type":"function_call","name":"shell","arguments":{},"call_id":"call_1"}}}}"#,
            arguments
        ),
        r#"{"timestamp":"2026-01-15T10:00:06.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"call_1","output":"file.txt"}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:07.000Z","type":"turn_context","payload":{"cwd":"/Users/test/codex-app"}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T10:00:08.000Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done."}]}}"#.to_string(),
    ]
}

fn make_home(
    temp: &TempDir,
    codex_home_override: Option<&Path>,
    arguments_as_object: bool,
) -> (PathBuf, PathBuf) {
    let root = codex_home_override
        .map(Path::to_path_buf)
        .unwrap_or_else(|| temp.path().join(".codex"));
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("create day dir");
    let rollout = day.join(format!("rollout-2026-01-15T10-00-00-{}.jsonl", SESSION_ID));
    write_lines(&rollout, &rollout_lines(arguments_as_object));
    (root, rollout)
}

fn writer_input(home: &Path) -> WriterInput {
    let env = environment(home);
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter
        .scan(&env, &installation, &[], None)
        .expect("scan succeeds");
    let session = outcome.sessions.into_iter().next().expect("one session");
    let page = adapter.page(&session, 0, 50).expect("page succeeds");
    WriterInput { session, messages: page.messages, parent_target_id: None }
}

fn count_rollout_files(root: &Path) -> usize {
    fn walk(dir: &Path, count: &mut usize) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, count);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("rollout-")
                    && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
                {
                    *count += 1;
                }
            }
        }
    }
    let mut count = 0;
    walk(root, &mut count);
    count
}

#[test]
fn discovers_home_override_environment_and_missing() {
    let temp = TempDir::new().expect("temp");
    let (root, _) = make_home(&temp, None, false);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());

    let installation = adapter.discover(&env, &PathOverrides::default());
    assert!(installation.status.is_available());
    assert_eq!(installation.store_path.as_deref(), Some(root.to_string_lossy().as_ref()));
    assert_eq!(installation.session_count, 1);
    assert_eq!(installation.location_source, LocationSource::DefaultLocation);

    let override_root = temp.path().join("custom-codex");
    let (_, _) = make_home(&temp, Some(&override_root), false);
    let overrides = PathOverrides {
        codex_home: Some(override_root.to_string_lossy().to_string()),
        ..PathOverrides::default()
    };
    let installation = adapter.discover(&env, &overrides);
    assert!(installation.status.is_available());
    assert_eq!(
        installation.store_path.as_deref(),
        Some(override_root.to_string_lossy().as_ref())
    );
    assert_eq!(installation.location_source, LocationSource::Override);

    let missing = TempDir::new().expect("temp");
    let missing_env = environment(missing.path());
    let missing_adapter = CodexAdapter::new(missing_env.clone());
    let installation = missing_adapter.discover(&missing_env, &PathOverrides::default());
    assert!(matches!(installation.status, InstallationStatus::NotFound));
}

#[test]
fn honors_codex_environment_variables() {
    let temp = TempDir::new().expect("temp");
    let env_home = temp.path().join("env-codex");
    make_home(&temp, Some(&env_home), false);

    let mut variables = BTreeMap::new();
    variables.insert(
        "CODEX_HOME".to_string(),
        env_home.to_string_lossy().to_string(),
    );
    let env = HostEnvironment::new(temp.path().to_path_buf(), variables);
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert!(installation.status.is_available());
    assert_eq!(
        installation.store_path.as_deref(),
        Some(env_home.to_string_lossy().as_ref())
    );
    assert_eq!(installation.location_source, LocationSource::Environment);

    let sqlite_home = temp.path().join("sqlite-codex");
    make_home(&temp, Some(&sqlite_home), false);
    let mut variables = BTreeMap::new();
    variables.insert(
        "CODEX_SQLITE_HOME".to_string(),
        sqlite_home.to_string_lossy().to_string(),
    );
    let env = HostEnvironment::new(temp.path().to_path_buf(), variables);
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert!(installation.status.is_available());
    assert_eq!(
        installation.store_path.as_deref(),
        Some(sqlite_home.to_string_lossy().as_ref())
    );
}

#[test]
fn scans_plain_rollout_and_reuses_unchanged_state() {
    let temp = TempDir::new().expect("temp");
    let (_, rollout) = make_home(&temp, None, false);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    assert_eq!(outcome.sessions.len(), 1);
    let session = &outcome.sessions[0];
    assert_eq!(session.original_id, SESSION_ID);
    assert_eq!(session.id, format!("codex:{}", SESSION_ID));
    assert_eq!(session.project_path, PROJECT_PATH);
    assert_eq!(session.title, "Build the importer");
    assert_eq!(session.tool_call_count, 1);
    assert_eq!(
        session.metadata.get("userPromptCount").and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        std::fs::canonicalize(session.source_path.as_deref().expect("source path")).expect("canon"),
        std::fs::canonicalize(&rollout).expect("canon")
    );
    assert_eq!(outcome.projects.len(), 1);
    assert_eq!(outcome.files_scanned, 1);
    assert_eq!(outcome.files_reused, 0);

    let second = adapter
        .scan(&env, &installation, &outcome.source_states, None)
        .expect("second scan");
    assert_eq!(second.files_scanned, 0);
    assert_eq!(second.files_reused, 1);
    assert_eq!(second.sessions.len(), 1);
}

#[test]
fn scans_and_pages_compressed_rollout_and_reports_invalid_compression() {
    let temp = TempDir::new().expect("temp");
    let (root, _) = make_home(&temp, None, false);
    let compressed_id = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    let lines: Vec<String> = rollout_lines(false)
        .into_iter()
        .map(|line| line.replace(SESSION_ID, compressed_id))
        .collect();
    let plain = format!("{}\n", lines.join("\n"));
    let compressed_bytes = zstd::encode_all(plain.as_bytes(), 0).expect("compress");
    let day = root.join("sessions/2026/01/15");
    let compressed_path = day.join(format!(
        "rollout-2026-01-15T10-00-01-{}.jsonl.zst",
        compressed_id
    ));
    std::fs::write(&compressed_path, compressed_bytes).expect("write compressed");

    let invalid_path = day.join(
        "rollout-2026-01-15T10-00-02-aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa.jsonl.zst",
    );
    std::fs::write(&invalid_path, [0x28u8, 0xB5, 0x2F, 0xFD]).expect("write invalid");

    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert!(installation.status.is_available());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    assert_eq!(outcome.sessions.len(), 2);
    assert!(outcome
        .issues
        .iter()
        .any(|issue| issue.kind == "compressed-rollout"));
    let compressed_session = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == compressed_id)
        .expect("compressed session");
    assert_eq!(compressed_session.title, "Build the importer");
    assert_eq!(compressed_session.project_path, PROJECT_PATH);
    let page = adapter.page(compressed_session, 0, 20).expect("page");
    assert_eq!(page.messages.len(), 6);
    assert_eq!(page.messages[0].role, MessageRole::User);
    assert_eq!(page.messages[0].content_parts, vec![ContentPart::text("Build the importer")]);
}

#[test]
fn parser_maps_messages_tools_reasoning_and_object_arguments() {
    let temp = TempDir::new().expect("temp");
    make_home(&temp, None, false);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];
    let page = adapter.page(session, 0, 20).expect("page");
    assert_eq!(
        page.messages.iter().map(|m| m.role).collect::<Vec<_>>(),
        vec![
            MessageRole::User,
            MessageRole::Assistant,
            MessageRole::Assistant,
            MessageRole::Assistant,
            MessageRole::User,
            MessageRole::Assistant,
        ]
    );
    assert_eq!(page.messages[0].content_parts, vec![ContentPart::text("Build the importer")]);
    assert!(page.messages[1]
        .content_parts
        .iter()
        .any(|part| matches!(part, ContentPart::Reasoning { .. })));
    assert_eq!(page.messages[2].content_parts, vec![ContentPart::text("Listing files.")]);
    let call = page.messages[3]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call),
            _ => None,
        })
        .expect("tool call");
    assert_eq!(call.name, "shell");
    assert_eq!(call.id.as_deref(), Some("call_1"));
    assert_eq!(
        call.input.get("command").and_then(|v| v.as_str()),
        Some("ls")
    );
    let result = page.messages[4]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result),
            _ => None,
        })
        .expect("tool result");
    assert_eq!(result.call_id.as_deref(), Some("call_1"));
    assert_eq!(result.output, "file.txt");
    assert_eq!(page.messages[5].content_parts, vec![ContentPart::text("Done.")]);
    assert_eq!(page.next_offset, None);

    let temp_object = TempDir::new().expect("temp");
    make_home(&temp_object, None, true);
    let env = environment(temp_object.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let page = adapter.page(&outcome.sessions[0], 0, 20).expect("page");
    let call = page
        .messages
        .iter()
        .flat_map(|message| message.content_parts.iter())
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call),
            _ => None,
        })
        .expect("tool call");
    assert_eq!(
        call.input.get("command").and_then(|v| v.as_str()),
        Some("ls")
    );
}

#[test]
fn paginates_with_stable_ids_and_offsets() {
    let temp = TempDir::new().expect("temp");
    make_home(&temp, None, false);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];

    let first = adapter.page(session, 0, 2).expect("page");
    assert_eq!(first.messages.len(), 2);
    assert_eq!(first.next_offset, Some(2));
    assert_eq!(first.messages[0].ordinal, 0);
    assert_eq!(first.messages[0].id, format!("{}:0", session.id));
    assert_eq!(first.messages[1].ordinal, 1);
    assert!(first.messages.iter().all(|m| m.metadata.contains_key("byteOffset")));

    let second = adapter.page(session, 2, 2).expect("page");
    assert_eq!(second.messages.len(), 2);
    assert_eq!(second.next_offset, Some(4));
    assert_eq!(second.messages[0].ordinal, 2);

    let last = adapter.page(session, 4, 2).expect("page");
    assert_eq!(last.messages.len(), 2);
    assert_eq!(last.next_offset, None);
    assert_eq!(last.messages[1].ordinal, 5);
}

#[test]
fn reports_malformed_and_blank_lines() {
    let temp = TempDir::new().expect("temp");
    let (root, _) = make_home(&temp, None, false);
    let rollout = root.join(format!(
        "sessions/2026/01/15/rollout-2026-01-15T11-00-00-{}.jsonl",
        SESSION_ID
    ));
    let body = r#"{"timestamp":"2026-01-15T11:00:00.000Z","type":"session_meta","payload":{"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","cwd":"/Users/test/codex-app"}}"#
        .to_string()
        + "\n   \n{broken\n"
        + r#"{"timestamp":"2026-01-15T11:00:02.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Hello"}]}}"#
        + "\n";
    std::fs::write(&rollout, body).expect("write");

    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let canonical_rollout = std::fs::canonicalize(&rollout).expect("canon");
    let session = outcome
        .sessions
        .iter()
        .find(|session| {
            session
                .source_path
                .as_deref()
                .and_then(|path| std::fs::canonicalize(path).ok())
                .map(|path| path == canonical_rollout)
                .unwrap_or(false)
        })
        .expect("rolled session");
    assert_eq!(
        session.metadata.get("malformedLines").and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        session.metadata.get("blankLines").and_then(|v| v.as_u64()),
        Some(1)
    );
    let page = adapter.page(session, 0, 10).expect("page");
    assert_eq!(page.issues.len(), 1);
    assert_eq!(page.issues[0].kind, "malformed-jsonl");
    assert!(page.issues[0].raw_preview.as_deref().unwrap_or("").contains("{broken"));
    assert_eq!(page.messages.len(), 1);
}

#[test]
fn reads_sqlite_threads_and_session_index_metadata() {
    let temp = TempDir::new().expect("temp");
    let (root, rollout) = make_home(&temp, None, false);
    let connection = Connection::open(root.join("state_5.sqlite")).expect("open");
    connection
        .execute_batch(
            r#"
            CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                cwd TEXT,
                rollout_path TEXT,
                created_at INTEGER,
                updated_at INTEGER,
                created_at_ms INTEGER,
                updated_at_ms INTEGER,
                preview TEXT,
                cli_version TEXT,
                model_provider TEXT,
                title TEXT,
                first_user_message TEXT
            );
            "#,
        )
        .expect("schema");
    connection
        .execute(
            "INSERT INTO threads (id, cwd, rollout_path, created_at, updated_at, created_at_ms, updated_at_ms, preview, cli_version, model_provider, title, first_user_message) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            rusqlite::params![
                SESSION_ID,
                "/Users/test/thread-cwd",
                rollout.to_string_lossy().to_string(),
                1768471200i64,
                1768471208i64,
                1768471200000i64,
                1768471208000i64,
                "preview",
                "thread-cli",
                "thread-provider",
                "Thread title",
                "Other first message",
            ],
        )
        .expect("insert thread");
    drop(connection);
    let index = root.join("session_index.jsonl");
    std::fs::write(
        &index,
        format!(
            "{{\"id\":\"{}\",\"thread_name\":\"Index title\",\"updated_at\":\"2026-01-15T10:00:09.000Z\"}}\n",
            SESSION_ID
        ),
    )
    .expect("write index");

    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert!(installation.status.is_available());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];
    assert_eq!(session.title, "Thread title");
    assert_eq!(session.project_path, PROJECT_PATH);
    assert_eq!(session.created_at, Some(
        chrono::DateTime::parse_from_rfc3339("2026-01-15T10:00:00Z")
            .expect("date")
            .with_timezone(&chrono::Utc)
    ));

    let destination = CodexDestination::new();
    let projects = destination
        .existing_project_ids(&root)
        .expect("project ids");
    assert!(projects.contains(&ProjectSummary::project_id("/Users/test/thread-cwd")));
    assert!(projects.contains(&ProjectSummary::project_id(PROJECT_PATH)));
    let ids = destination.session_ids(&root).expect("ids");
    assert!(ids.contains(SESSION_ID));
    let counts = destination.counts(SESSION_ID, &root).expect("counts");
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
}

#[test]
fn falls_back_to_session_index_title() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let rollout = day.join("rollout-2026-01-15T12-00-00-eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee.jsonl");
    std::fs::write(
        &rollout,
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee\"}}\n",
    )
    .expect("write");
    std::fs::write(
        root.join("session_index.jsonl"),
        "{\"id\":\"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee\",\"thread_name\":\"Indexed title\",\"updated_at\":\"2026-01-15T12:00:01Z\"}\n",
    )
    .expect("write index");
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    assert_eq!(outcome.sessions[0].title, "Indexed title");
    assert_eq!(outcome.sessions[0].project_path, "/");
}

#[test]
fn maps_completed_tool_items_and_fingerprint() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let rollout = day.join("rollout-2026-01-15T13-00-00-ffffffff-ffff-4fff-8fff-ffffffffffff.jsonl");
    let lines = [
        r#"{"timestamp":"2026-01-15T13:00:00.000Z","type":"session_meta","payload":{"id":"ffffffff-ffff-4fff-8fff-ffffffffffff","cwd":"/Users/test/codex-app"}}"#,
        r#"{"timestamp":"2026-01-15T13:00:01.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"command_execution","call_id":"item_1","command":["bash","-lc","ls -la"],"aggregated_output":"a.txt","exit_code":0}}}"#,
        r#"{"timestamp":"2026-01-15T13:00:02.000Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"command_execution","call_id":"item_1","command":["bash","-lc","ls -la"],"aggregated_output":"a.txt","exit_code":0}}}"#,
    ];
    write_lines(&rollout, &lines.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];
    assert_eq!(session.tool_call_count, 1);
    assert_eq!(session.message_count, 1);
    let page = adapter.page(session, 0, 10).expect("page");
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].role, MessageRole::Assistant);
    let call = match &page.messages[0].content_parts[0] {
        ContentPart::ToolCall { call } => call,
        other => panic!("expected tool call, got {:?}", other),
    };
    assert_eq!(call.name, "shell");
    assert_eq!(call.id.as_deref(), Some("item_1"));
    assert_eq!(
        call.input.get("command").and_then(|v| v.as_str()),
        Some("ls -la")
    );
    let result = match &page.messages[1].content_parts[0] {
        ContentPart::ToolResult { result } => result,
        other => panic!("expected tool result, got {:?}", other),
    };
    assert_eq!(result.call_id.as_deref(), Some("item_1"));
    assert_eq!(result.output, "a.txt");
    assert!(!result.is_error);

    let fingerprint = adapter
        .fingerprint(session)
        .expect("fingerprint")
        .expect("some fingerprint");
    let expected = std::fs::read(&rollout).expect("read");
    assert_eq!(fingerprint.size, expected.len() as i64);
    assert_eq!(fingerprint.sha256, berth_core::util::sha256_bytes(&expected));
}

#[test]
fn detects_subagent_metadata_and_parent_link() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let child_id = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    let rollout = day.join(format!("rollout-2026-01-15T14-00-00-{}.jsonl", child_id));
    let lines = [
        r#"{"timestamp":"2026-01-15T14:00:00.000Z","type":"session_meta","payload":{"id":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","cwd":"/Users/test/codex-app","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent-origin"}}},"berth_origin":{"agent":"codex","id":"child-origin"}}}"#.to_string(),
        r#"{"timestamp":"2026-01-15T14:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Child task"}]}}"#.to_string(),
    ];
    write_lines(&rollout, &lines);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];
    assert!(session.is_subagent);
    let parent = session.parent_session_id.as_deref().expect("parent");
    assert!(parent.starts_with("codex:"));
    let child_target = CodexDestination::new().target_session_id(AgentKind::Codex, "child-origin");
    let parent_target = CodexDestination::new().target_session_id(AgentKind::Codex, "parent-origin");
    assert_eq!(parent, format!("codex:{}", parent_target));
    assert_eq!(
        session.metadata.get("berth_origin"),
        Some(&serde_json::json!({"agent": "codex", "id": "child-origin"}))
    );
    let _ = child_target;
}

#[test]
fn writer_status_integrity_and_backup_kind() {
    let temp = TempDir::new().expect("temp");
    let destination = temp.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");
    let access = CodexDestination::new();
    let status = access.writer_status(&destination).expect("status");
    assert!(status.is_ready);
    assert_eq!(status.writer_version, "codex-1");
    assert_eq!(access.integrity_check(&destination).expect("check"), "ok");

    let file = temp.path().join("not-a-dir");
    std::fs::write(&file, "x").expect("write");
    let status = access.writer_status(&file).expect("status");
    assert!(!status.is_ready);
    assert_eq!(access.integrity_check(&file).expect("check"), "unreadable");

    let missing_parent = temp.path().join("missing/.codex");
    let status = access.writer_status(&missing_parent).expect("status");
    assert!(!status.is_ready);
    assert!(status.detail.contains("parent directory is missing"));

    let new_destination = temp.path().join("new-codex");
    let status = access.writer_status(&new_destination).expect("status");
    assert!(status.is_ready);
    assert!(status.detail.contains("will be created"));
}

#[test]
fn writer_creates_rollout_index_and_thread_and_destination_reads_it() {
    let source = TempDir::new().expect("temp");
    make_home(&source, None, false);
    let destination_home = TempDir::new().expect("temp");
    let destination = destination_home.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");

    let access = CodexDestination::new();
    let signature_empty = access.state_signature(&destination).expect("empty signature");
    assert_eq!(
        signature_empty,
        access.state_signature(&destination).expect("empty signature")
    );

    let input = writer_input(source.path());
    let original_id = input.session.original_id.clone();
    let writer = CodexWriter::new();
    let prepared = writer
        .prepare(&[input], &destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    assert_eq!(prepared.counts.sessions, 1);
    assert_eq!(prepared.counts.user_messages, 1);
    assert_eq!(prepared.counts.tool_calls, 1);
    let receipt = writer.apply(&prepared, &destination).expect("apply");
    assert!(!receipt.created_paths.is_empty());

    let target_id = prepared
        .target_id_by_origin
        .get(&original_id)
        .expect("target id")
        .clone();
    assert_eq!(target_id, access.target_session_id(AgentKind::Codex, &original_id));

    let files = count_rollout_files(&destination);
    assert_eq!(files, 1);
    let written = find_single_rollout(&destination);
    let name = written.file_name().and_then(|n| n.to_str()).expect("name");
    assert!(name.starts_with("rollout-"));
    assert!(name.contains(&target_id));
    let first_line = std::fs::read_to_string(&written)
        .expect("read rollout")
        .lines()
        .next()
        .expect("first line")
        .to_string();
    let meta: serde_json::Value = serde_json::from_str(&first_line).expect("parse");
    assert_eq!(meta.get("type").and_then(|v| v.as_str()), Some("session_meta"));
    assert_eq!(
        meta.pointer("/payload/id").and_then(|v| v.as_str()),
        Some(target_id.as_str())
    );
    assert_eq!(
        meta.pointer("/payload/cwd").and_then(|v| v.as_str()),
        Some(PROJECT_PATH)
    );
    assert_eq!(
        meta.pointer("/payload/berth_origin/agent").and_then(|v| v.as_str()),
        Some("codex")
    );
    assert_eq!(
        meta.pointer("/payload/berth_origin/id").and_then(|v| v.as_str()),
        Some(original_id.as_str())
    );

    let index_text = std::fs::read_to_string(destination.join("session_index.jsonl")).expect("index");
    assert!(index_text.contains(&target_id));

    let state = destination.join("state_5.sqlite");
    let connection = Connection::open(&state).expect("open state");
    let title: String = connection
        .query_row(
            "SELECT title FROM threads WHERE id = ?1",
            rusqlite::params![target_id],
            |row| row.get(0),
        )
        .expect("title");
    assert_eq!(title, "Build the importer");
    drop(connection);

    let origins = access.origin_map(&destination).expect("origins");
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].origin_id, original_id);
    assert_eq!(origins[0].target_session_id, target_id);
    assert_eq!(origins[0].origin_agent, Some(AgentKind::Codex));
    let counts = access.counts(&target_id, &destination).expect("counts");
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
    assert!(counts.messages > 0);

    match access.backup_kind(&destination) {
        BackupKind::Files { root, index_files } => {
            assert_eq!(root, destination);
            assert!(index_files
                .iter()
                .any(|path| path.file_name().and_then(|n| n.to_str()).unwrap_or("").starts_with("state_")));
            assert!(index_files.iter().any(|path| path.file_name().and_then(|n| n.to_str()) == Some("session_index.jsonl")));
        }
        BackupKind::Sqlite(_) => panic!("Codex backups are file-based"),
    }

    let signature_after = access.state_signature(&destination).expect("signature");
    assert_ne!(signature_empty, signature_after);
    assert_eq!(
        signature_after,
        access.state_signature(&destination).expect("signature")
    );
}

fn find_single_rollout(root: &Path) -> PathBuf {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("rollout-") && name.ends_with(".jsonl") {
                    found.push(path);
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(root, &mut found);
    assert_eq!(found.len(), 1);
    found.remove(0)
}

#[test]
fn writer_roundtrip_preserves_conversation() {
    let source = TempDir::new().expect("temp");
    make_home(&source, None, false);
    let destination_home = TempDir::new().expect("temp");
    let destination = destination_home.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");

    let env = environment(source.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let source_outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let source_session = source_outcome.sessions[0].clone();
    let source_page = adapter.page(&source_session, 0, 50).expect("page");
    let input = WriterInput {
        session: source_session.clone(),
        messages: source_page.messages,
        parent_target_id: None,
    };
    let writer = CodexWriter::new();
    let prepared = writer
        .prepare(&[input], &destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    writer.apply(&prepared, &destination).expect("apply");

    let dest_env = HostEnvironment::isolated(destination_home.path());
    let dest_adapter = CodexAdapter::new(dest_env.clone());
    let overrides = PathOverrides {
        codex_home: Some(destination.to_string_lossy().to_string()),
        ..PathOverrides::default()
    };
    let dest_installation = dest_adapter.discover(&dest_env, &overrides);
    assert!(dest_installation.status.is_available());
    let dest_outcome = dest_adapter
        .scan(&dest_env, &dest_installation, &[], None)
        .expect("dest scan");
    assert_eq!(dest_outcome.sessions.len(), 1);
    let dest_session = &dest_outcome.sessions[0];
    assert_eq!(dest_session.project_path, source_session.project_path);
    assert_eq!(dest_session.tool_call_count, 1);
    let dest_page = dest_adapter.page(dest_session, 0, 50).expect("dest page");
    let roles: Vec<MessageRole> = dest_page.messages.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        vec![
            MessageRole::User,
            MessageRole::Assistant,
            MessageRole::Assistant,
            MessageRole::Assistant,
            MessageRole::User,
            MessageRole::Assistant,
        ]
    );
    assert_eq!(dest_page.messages[0].content_parts, vec![ContentPart::text("Build the importer")]);
    assert!(dest_page.messages[1]
        .content_parts
        .iter()
        .any(|part| matches!(part, ContentPart::Reasoning { .. })));
    let call = dest_page.messages[3]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call),
            _ => None,
        })
        .expect("call");
    assert_eq!(call.name, "shell");
    let result = dest_page.messages[4]
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result),
            _ => None,
        })
        .expect("result");
    assert_eq!(result.output, "file.txt");
}

#[test]
fn writer_refuses_to_overwrite_and_rolls_back_failed_insert() {
    let source = TempDir::new().expect("temp");
    make_home(&source, None, false);
    let destination_home = TempDir::new().expect("temp");
    let destination = destination_home.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");

    let input = writer_input(source.path());
    let writer = CodexWriter::new();
    let prepared = writer
        .prepare(&[input], &destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    writer.apply(&prepared, &destination).expect("first apply");
    assert_eq!(count_rollout_files(&destination), 1);
    assert!(writer.apply(&prepared, &destination).is_err());
    assert_eq!(count_rollout_files(&destination), 1);

    let rollback_destination = destination_home.path().join("rollback-codex");
    std::fs::create_dir_all(&rollback_destination).expect("dir");
    let index = rollback_destination.join("session_index.jsonl");
    let original_index = "{\"id\":\"keep-me\",\"thread_name\":\"Existing\",\"updated_at\":\"2026-01-01T00:00:00Z\"}\n";
    std::fs::write(&index, original_index).expect("write index");
    let state = rollback_destination.join("state_5.sqlite");
    let connection = Connection::open(&state).expect("open");
    connection
        .execute_batch(
            r#"
            CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                rollout_path TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                source TEXT NOT NULL,
                model_provider TEXT NOT NULL,
                cwd TEXT NOT NULL,
                title TEXT NOT NULL,
                sandbox_policy TEXT NOT NULL,
                approval_mode TEXT NOT NULL
            );
            CREATE TRIGGER threads_abort BEFORE INSERT ON threads
            BEGIN
                SELECT RAISE(ABORT, 'forced insert failure');
            END;
            "#,
        )
        .expect("schema");
    drop(connection);

    let input = writer_input(source.path());
    let prepared = writer
        .prepare(&[input], &rollback_destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    assert!(writer.apply(&prepared, &rollback_destination).is_err());
    assert_eq!(count_rollout_files(&rollback_destination), 0);
    assert_eq!(
        std::fs::read_to_string(&index).expect("index"),
        original_index
    );
    let connection = Connection::open(&state).expect("open state");
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM threads", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 0);
}

#[test]
fn writer_inserts_into_existing_state_database_without_touching_other_threads() {
    let source = TempDir::new().expect("temp");
    make_home(&source, None, false);
    let destination_home = TempDir::new().expect("temp");
    let destination = destination_home.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");
    let state = destination.join("state_5.sqlite");
    let connection = Connection::open(&state).expect("open");
    connection
        .execute_batch(
            r#"
            CREATE TABLE threads (
                id TEXT PRIMARY KEY,
                rollout_path TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                source TEXT NOT NULL,
                model_provider TEXT NOT NULL,
                cwd TEXT NOT NULL,
                title TEXT NOT NULL,
                sandbox_policy TEXT NOT NULL,
                approval_mode TEXT NOT NULL,
                tokens_used INTEGER NOT NULL DEFAULT 0,
                has_user_event INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                cli_version TEXT NOT NULL DEFAULT '',
                first_user_message TEXT NOT NULL DEFAULT '',
                preview TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO threads (id, rollout_path, created_at, updated_at, source, model_provider, cwd, title, sandbox_policy, approval_mode)
            VALUES ('existing-thread', '/tmp/rollout.jsonl', 1, 1, 'cli', 'test', '/tmp', 'Keep', '{}', 'on-request');
            "#,
        )
        .expect("schema");
    drop(connection);

    let input = writer_input(source.path());
    let writer = CodexWriter::new();
    let prepared = writer
        .prepare(&[input], &destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    writer.apply(&prepared, &destination).expect("apply");
    let connection = Connection::open(&state).expect("open");
    let mut statement = connection
        .prepare("SELECT id, title FROM threads ORDER BY id")
        .expect("prepare query");
    let rows: Vec<(String, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query")
        .map(|row| row.expect("row"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|(id, title)| id == "existing-thread" && title == "Keep"));
}

#[test]
fn writer_links_subagent_parent_through_origin_marker() {
    let temp = TempDir::new().expect("temp");
    let destination = temp.path().join(".codex");
    std::fs::create_dir_all(&destination).expect("dir");
    let parent_origin_id = "parent-origin";
    let session = SessionSummary::new(
        AgentKind::Codex,
        "child-origin".to_string(),
        ProjectSummary::project_id(PROJECT_PATH),
        PROJECT_PATH.to_string(),
        "Child".to_string(),
    );
    let mut session = session;
    session.agent = AgentKind::Codex;
    session.parent_session_id = Some(format!("codex:{}", parent_origin_id));
    session.is_subagent = true;
    session.created_at = Some(chrono::Utc::now());
    session.updated_at = Some(chrono::Utc::now());
    let message = Message {
        id: format!("{}:0", session.id),
        session_id: session.id.clone(),
        ordinal: 0,
        role: MessageRole::User,
        timestamp: Some(chrono::Utc::now()),
        model: None,
        content_parts: vec![ContentPart::text("Child task")],
        metadata: BTreeMap::new(),
    };
    let input = WriterInput {
        session,
        messages: vec![message],
        parent_target_id: None,
    };
    let writer = CodexWriter::new();
    let prepared = writer
        .prepare(&[input], &destination, &std::collections::BTreeSet::new())
        .expect("prepare");
    writer.apply(&prepared, &destination).expect("apply");
    let access = CodexDestination::new();
    let origins = access.origin_map(&destination).expect("origins");
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].origin_id, "child-origin");
    assert_eq!(origins[0].origin_parent_id.as_deref(), Some(parent_origin_id));
    let expected_parent =
        access.target_session_id(AgentKind::Codex, parent_origin_id);
    assert_eq!(
        origins[0].parent_target_session_id.as_deref(),
        Some(expected_parent.as_str())
    );
}

#[test]
fn compressed_copy_is_shadowed_by_plain_and_flat_session_meta_parses() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let plain_path = day.join(format!("rollout-2026-01-15T10-00-00-{}.jsonl", SESSION_ID));
    write_lines(&plain_path, &rollout_lines(false));
    let compressed_lines: Vec<String> = rollout_lines(false)
        .into_iter()
        .map(|line| line.replace("Build the importer", "Compressed prompt"))
        .collect();
    let compressed_bytes =
        zstd::encode_all(format!("{}\n", compressed_lines.join("\n")).as_bytes(), 0)
            .expect("compress");
    let compressed_path = day.join(format!(
        "rollout-2026-01-15T10-00-00-{}.jsonl.zst",
        SESSION_ID
    ));
    std::fs::write(&compressed_path, compressed_bytes).expect("write compressed");
    let flat_path = day.join("rollout-2026-01-15T10-00-03-flat-session.jsonl");
    let flat_lines = [
        r#"{"type":"session_meta","id":"flat-session","cwd":"/Users/test/flat"}"#.to_string(),
        r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Flat prompt"}]}}"#.to_string(),
    ];
    write_lines(&flat_path, &flat_lines);

    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    assert_eq!(outcome.sessions.len(), 2);
    let main = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == SESSION_ID)
        .expect("main session");
    assert_eq!(main.title, "Build the importer");
    let flat = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == "flat-session")
        .expect("flat session");
    assert_eq!(flat.project_path, "/Users/test/flat");
    assert_eq!(flat.title, "Flat prompt");
}

#[test]
fn filters_injected_messages_and_extracts_ide_requests() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let rollout = day.join("rollout-2026-01-15T15-00-00-12345678-1234-4123-8123-123456789abc.jsonl");
    let lines = [
        r#"{"type":"session_meta","payload":{"id":"12345678-1234-4123-8123-123456789abc","cwd":"/tmp/project"}}"#.to_string(),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions\nthings"}]}}).to_string(),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>ctx</environment_context>"}]}}).to_string(),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# Context from my IDE setup:\nfiles\n## my request for codex: Fix the bug"}]}}).to_string(),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# Context from my IDE setup:\n## my request for codex:\nActual request"}]}}).to_string(),
    ];
    write_lines(&rollout, &lines);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let outcome = adapter.scan(&env, &installation, &[], None).expect("scan");
    let session = &outcome.sessions[0];
    assert_eq!(session.title, "Fix the bug");
    assert_eq!(
        session.metadata.get("userPromptCount").and_then(|v| v.as_u64()),
        Some(2)
    );
    let page = adapter.page(session, 0, 10).expect("page");
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].content_parts, vec![ContentPart::text("Fix the bug")]);
    assert_eq!(page.messages[1].content_parts, vec![ContentPart::text("Actual request")]);
}

#[test]
fn scanner_resumes_past_first_head_for_large_appended_rollout() {
    let temp = TempDir::new().expect("temp");
    let root = temp.path().join(".codex");
    let day = root.join("sessions/2026/01/15");
    std::fs::create_dir_all(&day).expect("dir");
    let rollout = day.join("rollout-2026-01-15T16-00-00-abcdefab-cdef-4abc-8def-abcdefabcdef.jsonl");
    let padding = "x".repeat(5_000);
    let lines = [
        r#"{"type":"session_meta","payload":{"id":"abcdefab-cdef-4abc-8def-abcdefabcdef","cwd":"/tmp/project"}}"#.to_string(),
        serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":padding}]}}).to_string(),
    ];
    write_lines(&rollout, &lines);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let first = adapter.scan(&env, &installation, &[], None).expect("scan");
    assert_eq!(first.sessions[0].message_count, 1);
    let first_offset = first.source_states[0].offset;
    let extra = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Second"}]}}"#;
    let mut content = std::fs::read_to_string(&rollout).expect("read");
    content.push_str(extra);
    content.push('\n');
    std::fs::write(&rollout, content).expect("write");
    let second = adapter
        .scan(&env, &installation, &first.source_states, None)
        .expect("scan");
    assert_eq!(second.files_scanned, 1);
    assert_eq!(second.files_reused, 0);
    assert_eq!(second.sessions[0].message_count, 2);
    assert_eq!(
        second.sessions[0].metadata.get("userPromptCount").and_then(|v| v.as_u64()),
        Some(2)
    );
    assert!(second.source_states[0].offset > first_offset);
}

#[test]
fn scanner_resumes_appended_plain_rollout() {
    let temp = TempDir::new().expect("temp");
    let (_, rollout) = make_home(&temp, None, false);
    let env = environment(temp.path());
    let adapter = CodexAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    let first = adapter.scan(&env, &installation, &[], None).expect("scan");
    let extra = r#"{"timestamp":"2026-01-15T10:00:09.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Second prompt"}]}}"#;
    let mut content = std::fs::read_to_string(&rollout).expect("read");
    content.push_str(extra);
    content.push('\n');
    std::fs::write(&rollout, content).expect("write");
    let second = adapter
        .scan(&env, &installation, &first.source_states, None)
        .expect("scan");
    assert_eq!(second.files_scanned, 1);
    assert_eq!(second.files_reused, 0);
    let session = &second.sessions[0];
    assert_eq!(session.message_count, 7);
    assert_eq!(
        session.metadata.get("userPromptCount").and_then(|v| v.as_u64()),
        Some(2)
    );
}
