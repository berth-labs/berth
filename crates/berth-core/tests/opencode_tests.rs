use chrono::{TimeZone, Utc};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use berth_core::agents::opencode::{OpenCodeAdapter, OpenCodeDestination, OpenCodeWriter};
use berth_core::agents::AgentAdapter;
use berth_core::environment::HostEnvironment;
use berth_core::migration::{BackupKind, DestinationAccess, DestinationWriter, WriterInput};
use berth_core::models::*;
use std::collections::BTreeSet;
use std::path::Path;

fn mixed_database_sql() -> &'static str {
    r#"
    CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
        time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, sandboxes TEXT NOT NULL);
    CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, workspace_id TEXT,
        parent_id TEXT, slug TEXT NOT NULL, directory TEXT NOT NULL, title TEXT, version TEXT NOT NULL,
        metadata TEXT, model TEXT, agent TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
        time_archived INTEGER);
    CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL,
        seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
    CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL,
        type TEXT NOT NULL, call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
        data TEXT NOT NULL, PRIMARY KEY (message_id, ordinal));
    CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, workspace_id TEXT, parent_id TEXT,
        slug TEXT NOT NULL, directory TEXT NOT NULL, path TEXT, title TEXT NOT NULL, version TEXT NOT NULL,
        metadata TEXT, agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER);
    CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER,
        time_updated INTEGER, data TEXT NOT NULL);
    CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
        time_created INTEGER, time_updated INTEGER, data TEXT NOT NULL);

    INSERT INTO project VALUES ('proj1', '/Users/test/other', 'other', 1, 1, '[]');
    INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, title, version, metadata, model, agent,
        time_created, time_updated) VALUES
      ('ses_v2main', 'proj1', NULL, 'v2main', '/Users/test/other', 'OpenCode native', '2.1.4', NULL,
       '{"id":"claude-haiku-5-5","providerID":"anthropic"}', 'build', 1793000000000, 1793000100000),
      ('ses_v2child', 'proj1', 'ses_v2main', 'v2child', '/Users/test/other', 'Helper', '2.1.4', NULL, NULL,
       'explore', 1793000010000, 1793000050000);
    INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data) VALUES
      ('msg_u1', 'ses_v2main', 'user', 0, 1793000000100, 1793000000100, '{"text":"Hello from OpenCode","files":[],"agents":[]}'),
      ('msg_a1', 'ses_v2main', 'assistant', 1, 1793000001000, 1793000001000,
       '{"model":{"id":"claude-haiku-5-5","providerID":"anthropic"},"content":[]}'),
      ('msg_s1', 'ses_v2child', 'assistant', 0, 1793000010100, 1793000010100, '{"content":[{"type":"text","text":"child"}]}'),
      ('msg_i1', 'ses_v2main', 'idle', 2, 1793000002000, 1793000002000, '{"outcome":"succeeded"}');
    INSERT INTO session_part (message_id, session_id, ordinal, type, call_id, time_created, time_updated, data) VALUES
      ('msg_a1', 'ses_v2main', 0, 'reasoning', NULL, 1793000001000, 1793000001000, '{"type":"reasoning","text":"thinking"}'),
      ('msg_a1', 'ses_v2main', 1, 'text', NULL, 1793000001000, 1793000001000, '{"type":"text","text":"Hi"}'),
      ('msg_a1', 'ses_v2main', 2, 'tool', 'call_9', 1793000001000, 1793000001000,
       '{"type":"tool","id":"call_9","name":"read","executed":false,"state":{"status":"completed","input":{"path":"/tmp/x"},"content":[{"type":"text","text":"contents"}]}}');
    INSERT INTO session (id, project_id, parent_id, slug, directory, title, version, metadata, agent, model, time_created, time_updated)
      VALUES ('ses_legacy1', 'proj1', NULL, 'legacy', '/Users/test/my-app', 'Legacy copy', 'claude-code-migrated',
       '{"claude_code_origin":"oldorigin-1111","is_subagent":false}', 'build', NULL, 1793000200000, 1793000200000);
    INSERT INTO message (id, session_id, time_created, time_updated, data) VALUES
      ('msg_leg1', 'ses_legacy1', 1793000200100, 1793000200100, '{"role":"user","ccOriginID":"x"}'),
      ('msg_leg2', 'ses_legacy1', 1793000200200, 1793000200200, '{"role":"assistant","modelID":"claude-opus-5-5","providerID":"anthropic"}');
    INSERT INTO part (id, message_id, session_id, time_created, time_updated, data) VALUES
      ('prt_1', 'msg_leg1', 'ses_legacy1', 1, 1, '{"type":"text","text":"Legacy prompt"}'),
      ('prt_2', 'msg_leg2', 'ses_legacy1', 2, 2, '{"type":"tool","callID":"toolu_L","tool":"bash","state":{"status":"completed","input":{"command":"pwd"},"output":"/tmp"}}'),
      ('prt_3', 'msg_leg2', 'ses_legacy1', 3, 3, '{"type":"step-start"}');
    "#
}

fn make_mixed_database(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(mixed_database_sql()).unwrap();
}

fn make_v2_database(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, time_active INTEGER NOT NULL DEFAULT 0,
            sandboxes TEXT NOT NULL);
        CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, workspace_id TEXT,
            parent_id TEXT, slug TEXT NOT NULL, directory TEXT NOT NULL, path TEXT, title TEXT, version TEXT NOT NULL,
            metadata TEXT, model TEXT, agent TEXT, cost REAL NOT NULL DEFAULT 0,
            tokens_input INTEGER NOT NULL DEFAULT 0, tokens_output INTEGER NOT NULL DEFAULT 0,
            tokens_reasoning INTEGER NOT NULL DEFAULT 0, tokens_cache_read INTEGER NOT NULL DEFAULT 0,
            tokens_cache_write INTEGER NOT NULL DEFAULT 0, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
            resume_attempts INTEGER NOT NULL DEFAULT 0, doorbell INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL,
            seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
        CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL,
            type TEXT NOT NULL, call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
            data TEXT NOT NULL, PRIMARY KEY (message_id, ordinal));
        "#,
    )
    .unwrap();
}

fn make_legacy_database(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, sandboxes TEXT NOT NULL);
        CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, workspace_id TEXT, parent_id TEXT,
            slug TEXT NOT NULL, directory TEXT NOT NULL, path TEXT, title TEXT NOT NULL, version TEXT NOT NULL,
            metadata TEXT, agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER);
        CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER,
            time_updated INTEGER, data TEXT NOT NULL);
        CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
            time_created INTEGER, time_updated INTEGER, data TEXT NOT NULL);
        "#,
    )
    .unwrap();
}

fn overrides(db: &Path) -> PathOverrides {
    PathOverrides {
        open_code_database: Some(db.to_string_lossy().to_string()),
        ..Default::default()
    }
}

fn scan_database(db: &Path, home: &Path) -> (HostEnvironment, OpenCodeAdapter, AgentInstallation, ScanOutcome) {
    let env = HostEnvironment::isolated(home);
    let adapter = OpenCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &overrides(db));
    let outcome = adapter.scan(&env, &installation, &[], None).unwrap();
    (env, adapter, installation, outcome)
}

fn timestamp(seconds: i64) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).unwrap()
}

fn fixture_conversation() -> (SessionSummary, Vec<Message>) {
    let mut session = SessionSummary::new(
        AgentKind::ClaudeCode,
        "v2-origin-1".to_string(),
        "p".to_string(),
        "/Users/t/v2-app".to_string(),
        "V2 write".to_string(),
    );
    session.created_at = Some(timestamp(1000));
    session.updated_at = Some(timestamp(1010));
    session.message_count = 2;
    let messages = vec![
        Message {
            id: "x:0".into(),
            session_id: session.id.clone(),
            ordinal: 0,
            role: MessageRole::User,
            timestamp: Some(timestamp(1001)),
            model: None,
            content_parts: vec![ContentPart::Text { text: "hello v2".into() }],
            metadata: Default::default(),
        },
        Message {
            id: "x:1".into(),
            session_id: session.id.clone(),
            ordinal: 1,
            role: MessageRole::Assistant,
            timestamp: Some(timestamp(1002)),
            model: Some("claude-opus-test".into()),
            content_parts: vec![
                ContentPart::Reasoning { text: "plan".into() },
                ContentPart::Text { text: "listing".into() },
                ContentPart::ToolCall {
                    call: ToolCall {
                        id: Some("t1".into()),
                        name: "Bash".into(),
                        input: json!({"command": "ls"}),
                        status: None,
                    },
                },
            ],
            metadata: Default::default(),
        },
        Message {
            id: "x:2".into(),
            session_id: session.id.clone(),
            ordinal: 2,
            role: MessageRole::User,
            timestamp: Some(timestamp(1003)),
            model: None,
            content_parts: vec![ContentPart::ToolResult {
                result: ToolResult {
                    call_id: Some("t1".into()),
                    output: "a.txt".into(),
                    is_error: false,
                    raw: None,
                },
            }],
            metadata: Default::default(),
        },
    ];
    (session, messages)
}

#[test]
fn opencode_discover_reports_available_unrecognised_and_env_locations() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let home = tempfile::tempdir().unwrap();
    let env = HostEnvironment::isolated(home.path());
    let adapter = OpenCodeAdapter::new(env.clone());

    let installation = adapter.discover(&env, &overrides(&db));
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(installation.location_source, LocationSource::Override);
    assert_eq!(installation.store_path.as_deref(), Some(db.to_string_lossy().as_ref()));
    let summary = installation.schema_summary.unwrap_or_default();
    assert!(summary.contains("v2 sessions"), "{summary}");
    assert!(summary.contains("legacy sessions"), "{summary}");

    // Directory override resolves to opencode.db inside it.
    let installation = adapter.discover(&env, &overrides(dir.path()));
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(installation.store_path.as_deref(), Some(db.to_string_lossy().as_ref()));

    // Unrecognised schema fails closed with a readable reason.
    let bad_dir = tempfile::tempdir().unwrap();
    let bad_db = bad_dir.path().join("opencode.db");
    Connection::open(&bad_db).unwrap().execute_batch("CREATE TABLE other (id INTEGER);").unwrap();
    let installation = adapter.discover(&env, &overrides(&bad_db));
    match installation.status {
        InstallationStatus::Unreadable { reason } => assert_eq!(reason, "Unrecognised schema"),
        other => panic!("expected unreadable, got {other:?}"),
    }

    // XDG_DATA_HOME convention.
    let xdg = tempfile::tempdir().unwrap();
    let xdg_db = xdg.path().join("opencode").join("opencode.db");
    std::fs::create_dir_all(xdg_db.parent().unwrap()).unwrap();
    make_legacy_database(&xdg_db);
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("XDG_DATA_HOME".to_string(), xdg.path().to_string_lossy().to_string());
    let env = HostEnvironment::new(home.path().to_path_buf(), variables);
    let adapter = OpenCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(installation.location_source, LocationSource::Environment);
    assert_eq!(installation.store_path.as_deref(), Some(xdg_db.to_string_lossy().as_ref()));

    // OPENCODE_DATA_HOME convention.
    let data_home = tempfile::tempdir().unwrap();
    let data_db = data_home.path().join("opencode.db");
    make_legacy_database(&data_db);
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("OPENCODE_DATA_HOME".to_string(), data_home.path().to_string_lossy().to_string());
    let env = HostEnvironment::new(home.path().to_path_buf(), variables);
    let adapter = OpenCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert_eq!(installation.location_source, LocationSource::Environment);
    assert_eq!(installation.store_path.as_deref(), Some(data_db.to_string_lossy().as_ref()));

    // Missing store.
    let empty_home = tempfile::tempdir().unwrap();
    let env = HostEnvironment::isolated(empty_home.path());
    let adapter = OpenCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::NotFound);
    assert!(installation.detail.starts_with("No opencode.db found. Checked:"));
}

#[test]
fn opencode_scan_unions_v2_and_legacy_sessions_with_projects_and_excerpts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let home = tempfile::tempdir().unwrap();
    let (_env, _adapter, installation, outcome) = scan_database(&db, home.path());
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(outcome.files_scanned, 1);
    assert!(outcome.source_states.is_empty());
    assert!(outcome.issues.is_empty());

    let ids: BTreeSet<String> = outcome.sessions.iter().map(|s| s.original_id.clone()).collect();
    assert_eq!(ids, BTreeSet::from(["ses_v2main".to_string(), "ses_v2child".to_string(), "ses_legacy1".to_string()]));

    let child = outcome.sessions.iter().find(|s| s.original_id == "ses_v2child").unwrap();
    assert!(child.is_subagent);
    assert_eq!(child.parent_session_id.as_deref(), Some("opencode:ses_v2main"));

    let legacy = outcome.sessions.iter().find(|s| s.original_id == "ses_legacy1").unwrap();
    assert_eq!(legacy.metadata.get("claude_code_origin").and_then(Value::as_str), Some("oldorigin-1111"));
    assert_eq!(legacy.message_count, 2);
    assert_eq!(legacy.tool_call_count, 1);
    assert_eq!(legacy.project_path, "/Users/test/my-app");
    assert_eq!(legacy.search_text, "Legacy prompt");
    assert_eq!(legacy.source_path.as_deref(), Some(db.to_string_lossy().as_ref()));

    let main = outcome.sessions.iter().find(|s| s.original_id == "ses_v2main").unwrap();
    assert_eq!(main.model.as_deref(), Some("anthropic/claude-haiku-5-5"));
    assert_eq!(main.message_count, 2, "user and assistant rows only");
    assert_eq!(main.tool_call_count, 1);
    assert_eq!(main.search_text, "Hello from OpenCode");
    assert_eq!(main.metadata.get("storageTable").and_then(Value::as_str), Some("session_v2"));
    assert_eq!(main.project_id, ProjectSummary::project_id("/Users/test/other"));

    let projects: BTreeSet<String> = outcome.projects.iter().map(|p| p.path.clone()).collect();
    assert_eq!(projects, BTreeSet::from(["/Users/test/other".to_string(), "/Users/test/my-app".to_string()]));
    let other = outcome.projects.iter().find(|p| p.path == "/Users/test/other").unwrap();
    assert_eq!(other.session_count, 1);
    assert_eq!(other.subagent_count, 1);
    assert_eq!(other.name, "other");
}

#[test]
fn opencode_scan_hides_legacy_sessions_below_v2_migration_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT,
            slug TEXT NOT NULL, directory TEXT NOT NULL, title TEXT, version TEXT NOT NULL, metadata TEXT,
            model TEXT, agent TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
        CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT NOT NULL,
            directory TEXT NOT NULL, title TEXT NOT NULL, version TEXT NOT NULL, metadata TEXT, agent TEXT,
            model TEXT, time_created INTEGER, time_updated INTEGER);
        CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT, time_created INTEGER, time_updated INTEGER);
        INSERT INTO kv VALUES ('migration.v1-v2', '{"phase":"completed"}', 5000, 5000);
        INSERT INTO session (id, project_id, slug, directory, title, version, time_created, time_updated)
            VALUES ('old-before-cutoff', 'p', 's', '/tmp/old', 'Old', 'v1', 1000, 4000);
        INSERT INTO session (id, project_id, slug, directory, title, version, time_created, time_updated)
            VALUES ('new-after-cutoff', 'p', 's', '/tmp/new', 'New', 'v1', 6000, 6000);
        "#,
    )
    .unwrap();
    drop(conn);
    let home = tempfile::tempdir().unwrap();
    let (_, _, _, outcome) = scan_database(&db, home.path());
    let ids: BTreeSet<String> = outcome.sessions.iter().map(|s| s.original_id.clone()).collect();
    assert_eq!(ids, BTreeSet::from(["new-after-cutoff".to_string()]));
}

#[test]
fn opencode_pages_v2_and_legacy_messages_with_parts_and_issues() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let home = tempfile::tempdir().unwrap();
    let (_env, adapter, _installation, outcome) = scan_database(&db, home.path());
    let main = outcome.sessions.iter().find(|s| s.original_id == "ses_v2main").unwrap();

    let page = adapter.page(main, 0, 10).unwrap();
    assert_eq!(page.next_offset, None);
    let roles: Vec<MessageRole> = page.messages.iter().map(|m| m.role).collect();
    assert_eq!(roles, vec![MessageRole::User, MessageRole::Assistant, MessageRole::System]);
    assert_eq!(page.messages[0].content_parts, vec![ContentPart::Text { text: "Hello from OpenCode".into() }]);
    let assistant = &page.messages[1];
    assert_eq!(assistant.model.as_deref(), Some("anthropic/claude-haiku-5-5"));
    assert!(assistant.content_parts.iter().any(|part| matches!(part, ContentPart::Reasoning { text } if text == "thinking")));
    let call = assistant
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(call.name, "read");
    assert_eq!(call.id.as_deref(), Some("call_9"));
    let result = assistant
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(result.output, "contents");
    assert!(!result.is_error);
    let idle = page.messages[2].content_parts.first().unwrap();
    assert!(matches!(idle, ContentPart::Unknown { kind, .. } if kind == "idle"));
    assert!(page.issues.iter().any(|issue| issue.kind == "unknown-part"));

    // Paging advances by offset and reports next_offset while more rows exist.
    let first = adapter.page(main, 0, 1).unwrap();
    assert_eq!(first.messages.len(), 1);
    assert_eq!(first.next_offset, Some(1));
    let second = adapter.page(main, 1, 1).unwrap();
    assert_eq!(second.messages.len(), 1);
    assert_eq!(second.messages[0].role, MessageRole::Assistant);
    assert_eq!(second.next_offset, Some(2));
    let third = adapter.page(main, 2, 1).unwrap();
    assert_eq!(third.next_offset, None);

    let legacy = outcome.sessions.iter().find(|s| s.original_id == "ses_legacy1").unwrap();
    let page = adapter.page(legacy, 0, 10).unwrap();
    assert_eq!(page.messages.len(), 2);
    let parts = &page.messages[1].content_parts;
    assert!(parts.iter().any(|part| matches!(part, ContentPart::ToolCall { call } if call.name == "bash")));
    assert!(parts.iter().any(|part| matches!(part, ContentPart::ToolResult { result } if result.output == "/tmp")));
    assert!(parts.iter().any(|part| matches!(part, ContentPart::Unknown { kind, .. } if kind == "step-start")));
    assert!(page.issues.iter().any(|issue| issue.kind == "unknown-part"));

    let mut orphan = main.clone();
    orphan.source_path = None;
    orphan.metadata.remove("databasePath");
    let page = adapter.page(&orphan, 0, 10).unwrap();
    assert!(page.messages.is_empty());
    assert_eq!(page.issues[0].kind, "no-database");
}

#[test]
fn opencode_destination_access_and_writer_status_work_on_mixed_store() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let destination = OpenCodeDestination::new();
    assert_eq!(destination.kind(), AgentKind::OpenCode);

    let origins = destination.origin_map(&db).unwrap();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].origin_id, "oldorigin-1111");
    assert_eq!(origins[0].origin_agent, Some(AgentKind::ClaudeCode));
    assert_eq!(origins[0].target_session_id, "ses_legacy1");
    assert_eq!(origins[0].title, "Legacy copy");

    let ids = destination.session_ids(&db).unwrap();
    assert_eq!(ids, BTreeSet::from(["ses_v2main".to_string(), "ses_v2child".to_string(), "ses_legacy1".to_string()]));

    let counts = destination.counts("ses_legacy1", &db).unwrap();
    assert_eq!(counts.messages, 2);
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
    let counts = destination.counts("ses_v2main", &db).unwrap();
    assert_eq!(counts.messages, 3);
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);

    assert_eq!(destination.integrity_check(&db).unwrap(), "ok");
    assert_eq!(destination.existing_project_ids(&db).unwrap(), BTreeSet::from(["proj1".to_string()]));
    let signature = destination.state_signature(&db).unwrap();
    assert_eq!(signature.len(), 64);
    assert_eq!(signature, destination.state_signature(&db).unwrap());

    let status = destination.writer_status(&db).unwrap();
    assert!(status.is_ready, "{}", status.detail);
    assert_eq!(status.writer_version, "native-2");
    assert!(status.detail.contains("v2 tables present"));

    match destination.backup_kind(&db) {
        BackupKind::Sqlite(path) => assert_eq!(path, db),
        other => panic!("unexpected backup kind: {other:?}"),
    }

    let claude_id = destination.target_session_id(AgentKind::ClaudeCode, "origin-1");
    assert_eq!(claude_id, destination.target_session_id(AgentKind::ClaudeCode, "origin-1"));
    assert_eq!(claude_id.len(), 30);
    assert!(claude_id.starts_with("ses_"));
    assert!(claude_id[4..].chars().all(|c| c.is_ascii_alphanumeric()));
    assert_ne!(claude_id, destination.target_session_id(AgentKind::ClaudeCode, "origin-2"));
    assert_ne!(claude_id, destination.target_session_id(AgentKind::Codex, "origin-1"));

    // The signature notices new rows.
    Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data)
             VALUES ('msg_new', 'ses_v2main', 'user', 3, 1793000003000, 1793000003000, '{\"text\":\"new\"}')",
            params![],
        )
        .unwrap();
    assert_ne!(signature, destination.state_signature(&db).unwrap());
}

#[test]
fn opencode_origin_map_reads_modern_and_legacy_keys() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_v2_database(&db);
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, title, version, metadata, agent, time_created, time_updated)
         VALUES (?1, 'p', ?2, 'slug', '/x', ?3, '2.1.4', ?4, 'build', 1, 2)",
        params![
            "child-target",
            "parent-target",
            "Child",
            json!({
                "berth_origin": {"agent": "codex", "id": "modern-1", "parent": "parent-origin-1"},
                "is_subagent": true
            })
            .to_string()
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, title, version, metadata, agent, time_created, time_updated)
         VALUES ('plain-target', 'p', NULL, 'slug', '/x', 'Plain', '2.1.4', '{\"berth_origin\":\"plain-id\"}', 'build', 1, 2)",
        params![],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, title, version, metadata, agent, time_created, time_updated)
         VALUES ('old-target', 'p', NULL, 'slug', '/x', 'Old', '2.1.4',
                 '{\"claude_code_origin\":\"old-1\",\"claude_code_parent\":\"old-parent\"}', 'build', 1, 2)",
        params![],
    )
    .unwrap();
    drop(conn);

    let origins = OpenCodeDestination::new().origin_map(&db).unwrap();
    assert_eq!(origins.len(), 3);

    let child = origins.iter().find(|record| record.target_session_id == "child-target").unwrap();
    assert_eq!(child.origin_agent, Some(AgentKind::Codex));
    assert_eq!(child.origin_id, "modern-1");
    assert_eq!(child.origin_parent_id.as_deref(), Some("parent-origin-1"));
    assert_eq!(child.parent_target_session_id.as_deref(), Some("parent-target"));

    let plain = origins.iter().find(|record| record.target_session_id == "plain-target").unwrap();
    assert_eq!(plain.origin_agent, None);
    assert_eq!(plain.origin_id, "plain-id");

    let old = origins.iter().find(|record| record.target_session_id == "old-target").unwrap();
    assert_eq!(old.origin_agent, Some(AgentKind::ClaudeCode));
    assert_eq!(old.origin_id, "old-1");
    assert_eq!(old.origin_parent_id.as_deref(), Some("old-parent"));
}

#[test]
fn opencode_writer_version_is_native_and_prefers_v2_on_v2_schema() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_v2_database(&db);
    let destination = OpenCodeDestination::new();
    let status = destination.writer_status(&db).unwrap();
    assert!(status.is_ready, "{}", status.detail);
    assert_eq!(status.writer_version, "native-2");

    let (session, messages) = fixture_conversation();
    let writer = OpenCodeWriter::new();
    assert_eq!(writer.kind(), AgentKind::OpenCode);
    assert_eq!(writer.writer_version(), "native-2");

    let prepared = writer
        .prepare(
            &[WriterInput { session: session.clone(), messages, parent_target_id: None }],
            &db,
            &BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(
        prepared.counts,
        LegacyCounts { projects: 1, sessions: 1, messages: 2, user_messages: 1, parts: 4, tool_calls: 1 }
    );
    assert!(prepared.skipped.is_empty());
    let expected_target = destination.target_session_id(AgentKind::ClaudeCode, "v2-origin-1");
    assert_eq!(prepared.target_id_by_origin.get("v2-origin-1"), Some(&expected_target));

    writer.apply(&prepared, &db).unwrap();

    let origin = destination
        .origin_map(&db)
        .unwrap()
        .into_iter()
        .find(|record| record.origin_id == "v2-origin-1")
        .expect("origin marker must be stored");
    assert_eq!(origin.target_session_id, expected_target);
    assert_eq!(origin.origin_agent, Some(AgentKind::ClaudeCode));

    let conn = Connection::open(&db).unwrap();
    let metadata_text: String = conn
        .query_row(
            "SELECT metadata FROM session_v2 WHERE id = ?1",
            params![origin.target_session_id],
            |row| row.get(0),
        )
        .unwrap();
    let metadata: Value = serde_json::from_str(&metadata_text).unwrap();
    assert_eq!(metadata["claude_code_origin"], json!("v2-origin-1"));
    assert_eq!(metadata["berth_origin"]["agent"], json!("claude-code"));
    assert_eq!(metadata["berth_origin"]["id"], json!("v2-origin-1"));
    assert_eq!(metadata["is_subagent"], json!(false));
    let version: String = conn
        .query_row(
            "SELECT version FROM session_v2 WHERE id = ?1",
            params![origin.target_session_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, "berth-migrated");

    let part_types: Vec<String> = conn
        .prepare("SELECT type FROM session_part WHERE session_id = ?1 ORDER BY rowid")
        .unwrap()
        .query_map(params![origin.target_session_id], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(part_types, vec!["text", "reasoning", "text", "tool"]);
    drop(conn);

    let home = tempfile::tempdir().unwrap();
    let (_env, adapter, _installation, outcome) = scan_database(&db, home.path());
    let written = outcome.sessions.iter().find(|s| s.original_id == origin.target_session_id).unwrap();
    let page = adapter.page(written, 0, 10).unwrap();
    assert_eq!(page.messages.iter().map(|m| m.role).collect::<Vec<_>>(), vec![MessageRole::User, MessageRole::Assistant]);
    assert_eq!(page.messages[0].content_parts.first(), Some(&ContentPart::Text { text: "hello v2".into() }));
    let assistant = &page.messages[1];
    assert!(assistant
        .content_parts
        .iter()
        .any(|part| matches!(part, ContentPart::ToolCall { call } if call.name == "Bash")));
    assert!(assistant
        .content_parts
        .iter()
        .any(|part| matches!(part, ContentPart::ToolResult { result } if result.output == "a.txt")));

    let counts = destination.counts(&origin.target_session_id, &db).unwrap();
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
    assert_eq!(counts.messages, 2);
    assert!(destination.existing_project_ids(&db).unwrap().contains("706d6229a4518faeb9cf0b75109513928e727cab"));
}

#[test]
fn opencode_writer_uses_v2_minimal_branch_on_legacy_shaped_session_v2_columns() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let (mut session, messages) = fixture_conversation();
    session.project_path = "/Users/t/minimal".into();
    session.parent_session_id = Some("claude-code:scope/parent-origin".into());
    session.is_subagent = true;
    let parent_target = OpenCodeDestination::new().target_session_id(AgentKind::ClaudeCode, "parent-origin");
    let writer = OpenCodeWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: session.clone(),
                messages,
                parent_target_id: Some(parent_target.clone()),
            }],
            &db,
            &BTreeSet::new(),
        )
        .unwrap();
    writer.apply(&prepared, &db).unwrap();

    let target = OpenCodeDestination::new().target_session_id(AgentKind::ClaudeCode, &session.original_id);
    let conn = Connection::open(&db).unwrap();
    let (parent_id, metadata_text): (Option<String>, String) = conn
        .query_row(
            "SELECT parent_id, metadata FROM session_v2 WHERE id = ?1",
            params![target],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(parent_target.as_str()));
    let metadata: Value = serde_json::from_str(&metadata_text).unwrap();
    assert_eq!(metadata["berth_origin"]["parent"], json!("parent-origin"));
    assert_eq!(metadata["claude_code_parent"], json!("parent-origin"));
}

#[test]
fn opencode_writer_falls_back_to_legacy_tables_when_v2_absent() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("legacy.db");
    make_legacy_database(&db);
    let destination = OpenCodeDestination::new();
    let status = destination.writer_status(&db).unwrap();
    assert!(status.is_ready, "{}", status.detail);
    assert_eq!(status.writer_version, "native-1");
    assert!(status.detail.starts_with("Legacy tables present"));

    let (session, messages) = fixture_conversation();
    let writer = OpenCodeWriter::new();
    let prepared = writer
        .prepare(&[WriterInput { session, messages, parent_target_id: None }], &db, &BTreeSet::new())
        .unwrap();
    assert_eq!(prepared.counts.sessions, 1);
    assert_eq!(prepared.counts.messages, 2);
    assert_eq!(prepared.counts.user_messages, 1);
    assert_eq!(prepared.counts.tool_calls, 1);
    writer.apply(&prepared, &db).unwrap();

    let origins = destination.origin_map(&db).unwrap();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].origin_id, "v2-origin-1");
    assert_eq!(origins[0].origin_agent, Some(AgentKind::ClaudeCode));
    assert_eq!(origins[0].title, "V2 write");

    let home = tempfile::tempdir().unwrap();
    let (_env, adapter, _installation, outcome) = scan_database(&db, home.path());
    let written = outcome.sessions.iter().find(|s| s.original_id == origins[0].target_session_id).unwrap();
    assert_eq!(written.metadata.get("claude_code_origin").and_then(Value::as_str), Some("v2-origin-1"));
    assert_eq!(written.metadata.get("storageTable").and_then(Value::as_str), Some("session"));
    let page = adapter.page(written, 0, 10).unwrap();
    assert_eq!(page.messages.iter().map(|m| m.role).collect::<Vec<_>>(), vec![MessageRole::User, MessageRole::Assistant]);
    assert_eq!(page.messages[0].content_parts.first(), Some(&ContentPart::Text { text: "hello v2".into() }));
    let counts = destination.counts(&origins[0].target_session_id, &db).unwrap();
    assert_eq!(counts.messages, 2);
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
}

#[test]
fn opencode_legacy_writer_mapping_matches_renderer_expectations() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("legacy.db");
    make_legacy_database(&db);

    let mut session = SessionSummary::new(
        AgentKind::ClaudeCode,
        "s-1".into(),
        "p".into(),
        "/Users/t/app".into(),
        "Fix the importer".into(),
    );
    session.created_at = Some(timestamp(1000));
    session.updated_at = Some(timestamp(1060));
    session.message_count = 3;
    let mut user_meta = std::collections::BTreeMap::new();
    user_meta.insert("recordIds".into(), json!(["rec-user-1"]));
    let mut assistant_meta = std::collections::BTreeMap::new();
    assistant_meta.insert("recordIds".into(), json!(["rec-asst-1"]));
    assistant_meta.insert("usage".into(), json!({"input_tokens": 5, "output_tokens": 7}));
    let messages = vec![
        Message {
            id: "claude-code:s-1:0".into(),
            session_id: session.id.clone(),
            ordinal: 0,
            role: MessageRole::User,
            timestamp: Some(timestamp(1001)),
            model: None,
            content_parts: vec![ContentPart::Text { text: "Fix it".into() }],
            metadata: user_meta,
        },
        Message {
            id: "claude-code:s-1:1".into(),
            session_id: session.id.clone(),
            ordinal: 1,
            role: MessageRole::Assistant,
            timestamp: Some(timestamp(1002)),
            model: Some("claude-opus-test".into()),
            content_parts: vec![
                ContentPart::Reasoning { text: "plan".into() },
                ContentPart::Text { text: "Listing files.".into() },
                ContentPart::ToolCall {
                    call: ToolCall {
                        id: Some("t1".into()),
                        name: "Bash".into(),
                        input: json!({"command": "ls"}),
                        status: None,
                    },
                },
            ],
            metadata: assistant_meta,
        },
        Message {
            id: "claude-code:s-1:2".into(),
            session_id: session.id.clone(),
            ordinal: 2,
            role: MessageRole::User,
            timestamp: Some(timestamp(1003)),
            model: None,
            content_parts: vec![ContentPart::ToolResult {
                result: ToolResult {
                    call_id: Some("t1".into()),
                    output: "a.txt".into(),
                    is_error: false,
                    raw: None,
                },
            }],
            metadata: Default::default(),
        },
        Message {
            id: "claude-code:s-1:3".into(),
            session_id: session.id.clone(),
            ordinal: 3,
            role: MessageRole::System,
            timestamp: Some(timestamp(1004)),
            model: None,
            content_parts: vec![ContentPart::Unknown { kind: "attachment:file".into(), raw: Value::Null }],
            metadata: Default::default(),
        },
    ];

    let writer = OpenCodeWriter::new();
    let prepared = writer
        .prepare(&[WriterInput { session, messages, parent_target_id: None }], &db, &BTreeSet::new())
        .unwrap();
    assert_eq!(prepared.counts.user_messages, 1, "the tool-result record is folded, not written as a prompt");
    assert_eq!(prepared.counts.messages, 2);
    assert_eq!(prepared.skipped.get("system message"), Some(&1));
    assert_eq!(prepared.counts.tool_calls, 1);
    assert_eq!(prepared.counts.projects, 1);
    writer.apply(&prepared, &db).unwrap();

    let destination = OpenCodeDestination::new();
    let target = destination.target_session_id(AgentKind::ClaudeCode, "s-1");
    assert_eq!(target.len(), 30);
    assert!(target.starts_with("ses_"));
    assert!(target[4..].chars().all(|c| c.is_ascii_alphanumeric()));
    assert_eq!(
        destination.existing_project_ids(&db).unwrap(),
        BTreeSet::from(["657596bb535abfa52d0485001b6d34185ee5a451".to_string()])
    );

    let conn = Connection::open(&db).unwrap();
    let mut stmt = conn
        .prepare("SELECT id, data FROM message WHERE session_id = ?1 ORDER BY time_created, id")
        .unwrap();
    let rows: Vec<(String, String)> = stmt
        .query_map(params![target], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows.len(), 2);
    let user_data: Value = serde_json::from_str(&rows[0].1).unwrap();
    let assistant_data: Value = serde_json::from_str(&rows[1].1).unwrap();
    assert_eq!(user_data["ccOriginID"], json!("rec-user-1"));
    assert_eq!(assistant_data["ccOriginID"], json!("rec-asst-1"));
    assert_eq!(assistant_data["parentID"], json!(rows[0].0));
    assert_eq!(assistant_data["modelID"], json!("claude-opus-test"));
    assert_eq!(assistant_data["providerID"], json!("anthropic"));
    assert_eq!(assistant_data["tokens"]["input"], json!(5));
    assert_eq!(assistant_data["tokens"]["output"], json!(7));

    let mut part_stmt = conn
        .prepare("SELECT data FROM part WHERE message_id = ?1 ORDER BY rowid")
        .unwrap();
    let parts: Vec<Value> = part_stmt
        .query_map(params![rows[1].0], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| serde_json::from_str(&row.unwrap()).unwrap())
        .collect();
    assert_eq!(parts.first().unwrap()["type"], json!("step-start"));
    assert!(parts.first().unwrap().get("time").is_some());
    assert_eq!(parts.last().unwrap()["type"], json!("step-finish"));
    let tool = parts.iter().find(|part| part["type"] == json!("tool")).unwrap();
    assert_eq!(tool["tool"], json!("Bash"));
    assert_eq!(tool["callID"], json!("t1"));
    assert_eq!(tool["state"]["output"], json!("a.txt"));
    assert_eq!(tool["state"]["status"], json!("completed"));
    assert_eq!(tool["state"]["time"]["compacted"], json!(false));
}

#[test]
fn opencode_legacy_writer_shares_projects_and_links_parents() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("legacy.db");
    make_legacy_database(&db);

    let mut main = SessionSummary::new(
        AgentKind::ClaudeCode,
        "s-1".into(),
        "p".into(),
        "/Users/t/app".into(),
        "Fix the importer".into(),
    );
    main.created_at = Some(timestamp(1000));
    main.updated_at = Some(timestamp(1060));
    let mut child = SessionSummary::new(
        AgentKind::ClaudeCode,
        "agent-1".into(),
        "p".into(),
        "/Users/t/app".into(),
        "Helper".into(),
    );
    child.parent_session_id = Some(main.id.clone());
    child.is_subagent = true;

    let destination = OpenCodeDestination::new();
    let main_target = destination.target_session_id(AgentKind::ClaudeCode, "s-1");
    let existing_project = "657596bb535abfa52d0485001b6d34185ee5a451".to_string();

    let writer = OpenCodeWriter::new();
    let prepared = writer
        .prepare(
            &[
                WriterInput { session: main.clone(), messages: vec![], parent_target_id: None },
                WriterInput {
                    session: child.clone(),
                    messages: vec![],
                    parent_target_id: Some(main_target.clone()),
                },
            ],
            &db,
            &BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(prepared.counts.projects, 1);
    assert_eq!(prepared.counts.sessions, 2);
    writer.apply(&prepared, &db).unwrap();

    let conn = Connection::open(&db).unwrap();
    let project_count: i64 = conn.query_row("SELECT COUNT(*) FROM project", [], |row| row.get(0)).unwrap();
    assert_eq!(project_count, 1);
    let parent_id: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM session WHERE id = ?1",
            params![destination.target_session_id(AgentKind::ClaudeCode, "agent-1")],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(parent_id.as_deref(), Some(main_target.as_str()));

    let prepared = writer
        .prepare(
            &[WriterInput { session: main, messages: vec![], parent_target_id: None }],
            &db,
            &[existing_project.clone()].into_iter().collect(),
        )
        .unwrap();
    assert_eq!(prepared.counts.projects, 0, "existing projects are not inserted again");
}

#[test]
fn opencode_writer_rolls_back_on_failed_legacy_apply() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("legacy.db");
    make_legacy_database(&db);
    let (session, messages) = fixture_conversation();
    let writer = OpenCodeWriter::new();
    // Two inputs with the same origin produce the same primary key; the second insert fails.
    let prepared = writer
        .prepare(
            &[
                WriterInput { session: session.clone(), messages: messages.clone(), parent_target_id: None },
                WriterInput { session, messages, parent_target_id: None },
            ],
            &db,
            &BTreeSet::new(),
        )
        .unwrap();
    let destination = OpenCodeDestination::new();
    let before = destination.session_ids(&db).unwrap();
    assert!(writer.apply(&prepared, &db).is_err());
    assert_eq!(destination.session_ids(&db).unwrap(), before);
    assert_eq!(destination.integrity_check(&db).unwrap(), "ok");
}

#[test]
fn opencode_v2_writer_rolls_back_on_failed_apply() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_v2_database(&db);
    let (session, messages) = fixture_conversation();
    let writer = OpenCodeWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput { session, messages, parent_target_id: None }],
            &db,
            &BTreeSet::new(),
        )
        .unwrap();
    writer.apply(&prepared, &db).unwrap();
    let destination = OpenCodeDestination::new();
    let before = destination.session_ids(&db).unwrap();
    // Applying the same payload again violates primary keys and must leave nothing new behind.
    assert!(writer.apply(&prepared, &db).is_err());
    assert_eq!(destination.session_ids(&db).unwrap(), before);
    assert_eq!(destination.integrity_check(&db).unwrap(), "ok");
}

#[test]
fn opencode_writer_status_guards_missing_and_partial_schemas() {
    let destination = OpenCodeDestination::new();

    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.db");
    let status = destination.writer_status(&missing).unwrap();
    assert!(!status.is_ready);
    assert_eq!(status.writer_version, "native-2");
    assert!(status.detail.contains("No OpenCode database at"));

    let empty = dir.path().join("empty.db");
    drop(Connection::open(&empty).unwrap());
    let status = destination.writer_status(&empty).unwrap();
    assert!(!status.is_ready);
    assert_eq!(status.writer_version, "native-1");
    assert_eq!(status.detail, "Missing tables: project, session, message, part.");

    // v2 sessions/messages/project without session_part fails closed instead of failing at apply.
    let partial = dir.path().join("partial.db");
    Connection::open(&partial)
        .unwrap()
        .execute_batch(
            r#"
            CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, sandboxes TEXT NOT NULL);
            CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT,
                slug TEXT NOT NULL, directory TEXT NOT NULL, title TEXT, version TEXT NOT NULL, metadata TEXT,
                model TEXT, agent TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
            CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL,
                seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
            "#,
        )
        .unwrap();
    let status = destination.writer_status(&partial).unwrap();
    assert!(!status.is_ready, "a v2 store without session_part cannot accept writes");

    // All four tables present but a required column missing also fails closed.
    let bad_columns = dir.path().join("bad-columns.db");
    Connection::open(&bad_columns)
        .unwrap()
        .execute_batch(
            r#"
            CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, sandboxes TEXT NOT NULL);
            CREATE TABLE session_v2 (id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT,
                slug TEXT NOT NULL, directory TEXT NOT NULL, title TEXT, version TEXT NOT NULL,
                model TEXT, agent TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
            CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL,
                seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
            CREATE TABLE session_part (message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL,
                type TEXT NOT NULL, call_id TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
                data TEXT NOT NULL, PRIMARY KEY (message_id, ordinal));
            "#,
        )
        .unwrap();
    let status = destination.writer_status(&bad_columns).unwrap();
    assert!(!status.is_ready, "missing session_v2.metadata must fail closed");

    // A table set that exists but lacks a column the legacy writer binds fails closed too.
    let bad_legacy = dir.path().join("bad-legacy-columns.db");
    Connection::open(&bad_legacy)
        .unwrap()
        .execute_batch(
            r#"
            CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT,
                time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, sandboxes TEXT NOT NULL);
            CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT,
                slug TEXT NOT NULL, directory TEXT NOT NULL, path TEXT, title TEXT NOT NULL, version TEXT NOT NULL,
                agent TEXT, model TEXT, time_created INTEGER, time_updated INTEGER);
            CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER,
                time_updated INTEGER, data TEXT NOT NULL);
            CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
                time_created INTEGER, time_updated INTEGER, data TEXT NOT NULL);
            "#,
        )
        .unwrap();
    let status = destination.writer_status(&bad_legacy).unwrap();
    assert!(!status.is_ready, "missing session.metadata must fail closed");
    assert!(status.detail.contains("Missing columns"), "{}", status.detail);
    assert!(status.detail.contains("session.metadata"), "{}", status.detail);

    let complete = dir.path().join("complete.db");
    make_v2_database(&complete);
    let status = destination.writer_status(&complete).unwrap();
    assert!(status.is_ready);
    assert_eq!(status.writer_version, "native-2");
    assert!(status.detail.contains("v2 tables present"));
}

#[test]
fn opencode_adapter_fingerprints_shared_database_and_json_files() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("opencode.db");
    make_mixed_database(&db);
    let home = tempfile::tempdir().unwrap();
    let (_env, adapter, _installation, outcome) = scan_database(&db, home.path());
    let main = outcome.sessions.iter().find(|s| s.original_id == "ses_v2main").unwrap();
    let fingerprint = adapter.fingerprint(main).unwrap().expect("database fingerprint");
    assert_eq!(fingerprint.path, db.to_string_lossy());
    assert_eq!(fingerprint.size, std::fs::metadata(&db).unwrap().len() as i64);
    assert_eq!(fingerprint.sha256, berth_core::util::sha256_file(&db).unwrap());
    assert!(fingerprint.modified_at.is_some());

    let mut unlinked = main.clone();
    unlinked.source_path = None;
    assert!(adapter.fingerprint(&unlinked).unwrap().is_none());
}

#[test]
fn opencode_legacy_json_store_is_discovered_scanned_and_paged() {
    let dir = tempfile::tempdir().unwrap();
    let storage = dir.path().join("storage");
    let session_dir = storage.join("session").join("project");
    let message_dir = storage.join("message").join("ses_json");
    let part_dir = storage.join("part").join("msg_j1");
    let part2_dir = storage.join("part").join("msg_j2");
    std::fs::create_dir_all(&session_dir).unwrap();
    std::fs::create_dir_all(&message_dir).unwrap();
    std::fs::create_dir_all(&part_dir).unwrap();
    std::fs::create_dir_all(&part2_dir).unwrap();

    let session_file = session_dir.join("ses_json.json");
    std::fs::write(
        &session_file,
        json!({
            "id": "ses_json",
            "projectID": "proj_json",
            "directory": "/Users/t/json-app",
            "title": "JSON session",
            "version": "1.0",
            "time": {"created": 1700000000000i64, "updated": 1700000001000i64}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        message_dir.join("m1.json"),
        json!({"id": "msg_j1", "time": {"created": 1700000000100i64}, "role": "user"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        message_dir.join("m2.json"),
        json!({"id": "msg_j2", "time": {"created": 1700000000200i64}, "role": "assistant", "modelID": "claude-x", "providerID": "anthropic"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        part_dir.join("p1.json"),
        json!({"type": "text", "text": "Hello JSON"}).to_string(),
    )
    .unwrap();
    std::fs::write(
        part2_dir.join("p1.json"),
        json!({"type": "tool", "callID": "jcall", "tool": "read", "state": {"status": "completed", "input": {}, "output": "ok"}}).to_string(),
    )
    .unwrap();

    let home = tempfile::tempdir().unwrap();
    let env = HostEnvironment::isolated(home.path());
    let adapter = OpenCodeAdapter::new(env.clone());
    let installation = adapter.discover(&env, &overrides(dir.path()));
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(installation.schema_summary.as_deref(), Some("JSON sessions"));
    assert_eq!(installation.store_path.as_deref(), Some(dir.path().to_string_lossy().as_ref()));

    let outcome = adapter.scan(&env, &installation, &[], None).unwrap();
    assert_eq!(outcome.sessions.len(), 1);
    let session = &outcome.sessions[0];
    assert_eq!(session.original_id, "ses_json");
    assert_eq!(session.metadata.get("storageKind").and_then(Value::as_str), Some("json"));
    assert_eq!(session.project_path, "/Users/t/json-app");
    assert_eq!(session.message_count, 2);
    assert_eq!(session.tool_call_count, 1);
    assert_eq!(session.search_text, "Hello JSON");
    assert_eq!(session.source_path.as_deref(), Some(session_file.to_string_lossy().as_ref()));
    assert_eq!(outcome.projects.len(), 1);
    assert_eq!(outcome.projects[0].name, "json-app");

    let page = adapter.page(session, 0, 10).unwrap();
    assert_eq!(page.messages.len(), 2);
    assert_eq!(page.messages[0].role, MessageRole::User);
    assert_eq!(page.messages[0].content_parts, vec![ContentPart::Text { text: "Hello JSON".into() }]);
    assert_eq!(page.messages[1].model.as_deref(), Some("anthropic/claude-x"));
    assert!(page.messages[1].content_parts.iter().any(|part| matches!(part, ContentPart::ToolCall { call } if call.name == "read")));

    let fingerprint = adapter.fingerprint(session).unwrap().expect("json file fingerprint");
    assert_eq!(fingerprint.path, session_file.to_string_lossy());
    assert_eq!(fingerprint.sha256, berth_core::util::sha256_file(&session_file).unwrap());
}
