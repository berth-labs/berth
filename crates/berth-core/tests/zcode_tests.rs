use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};
use berth_core::agents::AgentAdapter;
use berth_core::agents::zcode::{ZCodeAdapter, ZCodeDestination, ZCodeWriter};
use berth_core::environment::HostEnvironment;
use berth_core::migration::{DestinationAccess, DestinationWriter, WriterInput};
use berth_core::models::*;
use berth_core::util::sha256_file;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use tempfile::TempDir;

const MAIN_SESSION_ID: &str = "sess_11111111-1111-4111-8111-111111111111";
const CHILD_SESSION_ID: &str = "sess_22222222-2222-4222-8222-222222222222";
const DELETED_SESSION_ID: &str = "sess_33333333-3333-4333-8333-333333333333";
const FORK_SESSION_ID: &str = "sess_44444444-4444-4444-8444-444444444444";
const WORKFLOW_SESSION_ID: &str = "sess_55555555-5555-4555-8555-555555555555";
const SIDE_CHAT_SESSION_ID: &str = "sess_66666666-6666-4666-8666-666666666666";
const HIDDEN_SESSION_ID: &str = "sess_77777777-7777-4777-8777-777777777777";
const PROJECT_PATH: &str = "/Users/test/my-app";
const PROJECT_ID: &str = "proj_users-test-my-app";

fn environment(home: &Path) -> HostEnvironment {
    HostEnvironment::isolated(home.to_path_buf())
}

fn default_database(home: &Path) -> std::path::PathBuf {
    let database = home.join(".zcode/cli/db/db.sqlite");
    if let Some(parent) = database.parent() {
        std::fs::create_dir_all(parent).expect("create database directory");
    }
    database
}

fn make_database(
    path: &Path,
    include_sample_conversation: bool,
    include_triggers: bool,
    include_time_deleted: bool,
) -> Result<(), rusqlite::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create database directory");
    }
    let conn = Connection::open(path)?;
    let deleted_column = if include_time_deleted {
        ", time_deleted INTEGER"
    } else {
        ""
    };
    conn.execute_batch(&format!(
        r#"
        CREATE TABLE session (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            workspace_id TEXT,
            parent_id TEXT,
            slug TEXT NOT NULL,
            directory TEXT NOT NULL,
            path TEXT,
            title TEXT NOT NULL,
            version TEXT NOT NULL,
            time_created INTEGER NOT NULL,
            time_updated INTEGER NOT NULL,
            task_type TEXT NOT NULL DEFAULT 'interactive',
            title_source TEXT NOT NULL DEFAULT 'first_input'{deleted_column}
        );
        CREATE TABLE message (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            time_created INTEGER NOT NULL,
            time_updated INTEGER NOT NULL,
            data TEXT NOT NULL,
            sequence INTEGER
        );
        CREATE TABLE part (
            id TEXT PRIMARY KEY,
            message_id TEXT NOT NULL,
            session_id TEXT NOT NULL,
            time_created INTEGER NOT NULL,
            time_updated INTEGER NOT NULL,
            data TEXT NOT NULL,
            sequence INTEGER
        );
        "#
    ))?;
    if include_triggers {
        conn.execute_batch(
            r#"
            CREATE TRIGGER message_sequence_autofill
            AFTER INSERT ON message
            WHEN new.sequence IS NULL
            BEGIN
              UPDATE message
              SET sequence = (
                SELECT COALESCE(MAX(sequence), -1) + 1
                FROM message
                WHERE session_id = new.session_id
              )
              WHERE id = new.id;
            END;
            CREATE TRIGGER part_sequence_autofill
            AFTER INSERT ON part
            WHEN new.sequence IS NULL
            BEGIN
              UPDATE part
              SET sequence = (
                SELECT COALESCE(MAX(sequence), -1) + 1
                FROM part
                WHERE message_id = new.message_id
              )
              WHERE id = new.id;
            END;
            "#,
        )?;
    }
    if include_sample_conversation {
        conn.execute_batch(&format!(
            r#"
            INSERT INTO session (id, project_id, parent_id, slug, directory, path, title, version, time_created, time_updated, task_type, title_source)
            VALUES
              ('{main}', '{project_id}', NULL, '{main}', '{project_path}', '{project_path}', 'Fixture session', '0.18.4', 1700000000000, 1700000060000, 'interactive', 'first_input'),
              ('{child}', '{project_id}', '{main}', '{child}', '{project_path}', '{project_path}', 'Helper', '0.18.4', 1700000010000, 1700000020000, 'subagent_child', 'first_input');
            INSERT INTO message (id, session_id, time_created, time_updated, data, sequence) VALUES
              ('msg_user_1', '{main}', 1700000000100, 1700000000100, '{{"role":"user","time":{{"created":1700000000100}},"semantics":{{"kind":"user_prompt","transcriptVisibility":"visible"}}}}', NULL),
              ('msg_asst_1', '{main}', 1700000000200, 1700000000200, '{{"role":"assistant","time":{{"created":1700000000200}},"modelID":"test-model","providerID":"test","parentID":"msg_user_1"}}', NULL),
              ('msg_child_1', '{child}', 1700000010100, 1700000010100, '{{"role":"user","time":{{"created":1700000010100}}}}', NULL);
            INSERT INTO part (id, message_id, session_id, time_created, time_updated, data, sequence) VALUES
              ('part_00000001_user', 'msg_user_1', '{main}', 1700000000100, 1700000000100, '{{"type":"text","text":"List the files"}}', NULL),
              ('part_00000002_start', 'msg_asst_1', '{main}', 1700000000200, 1700000000200, '{{"type":"step-start"}}', NULL),
              ('part_00000003_tool', 'msg_asst_1', '{main}', 1700000000200, 1700000000200, '{{"type":"tool","callID":"call_1","tool":"bash","state":{{"status":"completed","input":{{"command":"ls"}},"output":"file.txt","title":"bash","time":{{"start":1700000000200,"end":1700000000300}}}}}}', NULL),
              ('part_00000004_finish', 'msg_asst_1', '{main}', 1700000000200, 1700000000200, '{{"type":"step-finish","reason":"tool-calls"}}', NULL),
              ('part_00000005_child', 'msg_child_1', '{child}', 1700000010100, 1700000010100, '{{"type":"text","text":"Help"}}', NULL);
            "#,
            main = MAIN_SESSION_ID,
            child = CHILD_SESSION_ID,
            project_id = PROJECT_ID,
            project_path = PROJECT_PATH,
        ))?;
    }
    Ok(())
}

fn insert_session(
    path: &Path,
    id: &str,
    title: &str,
    task_type: &str,
    parent_id: Option<&str>,
    time_deleted: Option<i64>,
) -> Result<(), rusqlite::Error> {
    let conn = Connection::open(path)?;
    let mut has_time_deleted = false;
    {
        let mut stmt = conn.prepare("PRAGMA table_info(session)")?;
        let mapped = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for column in mapped {
            if column? == "time_deleted" {
                has_time_deleted = true;
            }
        }
    }
    if has_time_deleted {
        conn.execute(
            "INSERT INTO session (id, project_id, parent_id, slug, directory, path, title, version, time_created, time_updated, task_type, title_source, time_deleted) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '0.18.4', 1700000030000, 1700000040000, ?8, 'first_input', ?9)",
            params![
                id,
                PROJECT_ID,
                parent_id,
                id,
                PROJECT_PATH,
                PROJECT_PATH,
                title,
                task_type,
                time_deleted
            ],
        )?;
    } else {
        conn.execute(
            "INSERT INTO session (id, project_id, parent_id, slug, directory, path, title, version, time_created, time_updated, task_type, title_source) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '0.18.4', 1700000030000, 1700000040000, ?8, 'first_input')",
            params![
                id,
                PROJECT_ID,
                parent_id,
                id,
                PROJECT_PATH,
                PROJECT_PATH,
                title,
                task_type
            ],
        )?;
    }
    Ok(())
}

fn insert_message(
    path: &Path,
    id: &str,
    session_id: &str,
    sequence: i64,
    data: &str,
) -> Result<(), rusqlite::Error> {
    let conn = Connection::open(path)?;
    conn.execute(
        "INSERT INTO message (id, session_id, time_created, time_updated, data, sequence) \
         VALUES (?1, ?2, 1700000000100, 1700000000100, ?3, ?4)",
        params![id, session_id, data, sequence],
    )?;
    Ok(())
}

fn insert_part(
    path: &Path,
    id: &str,
    message_id: &str,
    session_id: &str,
    sequence: i64,
    data: &str,
) -> Result<(), rusqlite::Error> {
    let conn = Connection::open(path)?;
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, time_updated, data, sequence) \
         VALUES (?1, ?2, ?3, 1700000000100, 1700000000100, ?4, ?5)",
        params![id, message_id, session_id, data, sequence],
    )?;
    Ok(())
}

fn timestamp(seconds: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(seconds, 0).expect("valid timestamp")
}

fn source_session(
    agent: AgentKind,
    origin: &str,
    project_path: &str,
    title: &str,
) -> SessionSummary {
    SessionSummary::new(
        agent,
        origin.to_string(),
        "p".to_string(),
        project_path.to_string(),
        title.to_string(),
    )
}

fn user_message(id: &str, session_id: &str, ordinal: usize, text: &str) -> Message {
    Message {
        id: id.to_string(),
        session_id: session_id.to_string(),
        ordinal,
        role: MessageRole::User,
        timestamp: Some(timestamp(1_700_000_001)),
        model: None,
        content_parts: vec![ContentPart::text(text)],
        metadata: BTreeMap::new(),
    }
}

#[test]
fn discover_and_scan_maps_sessions_and_projects() {
    let dir = TempDir::new().unwrap();
    let database = default_database(dir.path());
    make_database(&database, true, true, false).unwrap();

    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let installation = adapter.discover(&environment(dir.path()), &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(
        installation.store_path.as_deref(),
        Some(database.to_string_lossy().as_ref())
    );
    assert_eq!(
        installation.location_source,
        LocationSource::DefaultLocation
    );
    assert_eq!(
        installation.schema_summary.as_deref(),
        Some("session, message, part")
    );
    assert!(installation.detail.contains("db.sqlite"));

    let progress_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let events = progress_events.clone();
    let callback = move |progress: ScanProgress| {
        events.lock().unwrap().push(progress);
    };
    let outcome = adapter
        .scan(
            &environment(dir.path()),
            &installation,
            &[],
            Some(&callback),
        )
        .unwrap();
    assert_eq!(outcome.sessions.len(), 2);
    assert_eq!(outcome.files_scanned, 1);
    assert_eq!(outcome.source_states.len(), 0);
    assert_eq!(
        *progress_events.lock().unwrap(),
        vec![ScanProgress {
            completed: 1,
            total: 1
        }]
    );

    let main = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == MAIN_SESSION_ID)
        .unwrap();
    assert_eq!(main.project_path, PROJECT_PATH);
    assert_eq!(
        main.source_path.as_deref(),
        Some(database.to_string_lossy().as_ref())
    );
    assert_eq!(main.message_count, 2);
    assert_eq!(main.tool_call_count, 1);
    assert_eq!(
        main.metadata
            .get("userPromptCount")
            .and_then(|v| v.as_u64()),
        Some(1)
    );
    assert_eq!(
        main.metadata.get("taskType").and_then(|v| v.as_str()),
        Some("interactive")
    );
    assert!(main.search_text.contains("List the files"));
    assert!(!main.is_subagent);
    assert_eq!(main.created_at, Some(timestamp_millis(1_700_000_000_000)));
    assert_eq!(main.updated_at, Some(timestamp_millis(1_700_000_060_000)));

    let child = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == CHILD_SESSION_ID)
        .unwrap();
    assert!(child.is_subagent);
    assert_eq!(
        child.parent_session_id.as_deref(),
        Some(format!("zcode:{MAIN_SESSION_ID}").as_str())
    );
    assert_eq!(child.subagent_type.as_deref(), Some("subagent_child"));

    assert_eq!(outcome.projects.len(), 1);
    let project = &outcome.projects[0];
    assert_eq!(project.id, ProjectSummary::project_id(PROJECT_PATH));
    assert_eq!(project.agent, AgentKind::Zcode);
    assert_eq!(project.path, PROJECT_PATH);
    assert_eq!(project.name, "my-app");
    assert_eq!(project.session_count, 1);
    assert_eq!(project.subagent_count, 1);
    assert_eq!(
        project.last_activity_at,
        Some(timestamp_millis(1_700_000_060_000))
    );

    let fingerprint = adapter.fingerprint(main).unwrap().unwrap();
    assert_eq!(fingerprint.path, database.to_string_lossy().as_ref());
    assert_eq!(fingerprint.sha256, sha256_file(&database).unwrap());
    assert!(fingerprint.size > 0);
}

fn timestamp_millis(millis: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(millis).expect("valid timestamp")
}

#[test]
fn discover_honors_override_environment_and_unreadable_schema() {
    let dir = TempDir::new().unwrap();
    let custom = dir.path().join("custom.sqlite");
    make_database(&custom, false, true, false).unwrap();
    let adapter = ZCodeAdapter::new(environment(dir.path()));

    let overrides = PathOverrides {
        zcode_database: Some(custom.to_string_lossy().to_string()),
        ..Default::default()
    };
    let installation = adapter.discover(&environment(dir.path()), &overrides);
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(installation.location_source, LocationSource::Override);

    let database_dir = dir.path().join("override-dir");
    std::fs::create_dir_all(&database_dir).unwrap();
    make_database(&database_dir.join("db.sqlite"), false, true, false).unwrap();
    let directory_overrides = PathOverrides {
        zcode_database: Some(database_dir.to_string_lossy().to_string()),
        ..Default::default()
    };
    let dir_installation = adapter.discover(&environment(dir.path()), &directory_overrides);
    assert_eq!(dir_installation.status, InstallationStatus::Available);
    assert_eq!(
        dir_installation.store_path.as_deref(),
        Some(database_dir.join("db.sqlite").to_string_lossy().as_ref())
    );

    let mut variables = BTreeMap::new();
    variables.insert("ZCODE_DB".to_string(), custom.to_string_lossy().to_string());
    let env = HostEnvironment::new(dir.path().to_path_buf(), variables);
    let db_installation = adapter.discover(&env, &PathOverrides::default());
    assert_eq!(db_installation.status, InstallationStatus::Available);
    assert_eq!(db_installation.location_source, LocationSource::Environment);

    let home_root = dir.path().join("zcode-home");
    std::fs::create_dir_all(home_root.join("cli/db")).unwrap();
    let home_db = home_root.join("cli/db/db.sqlite");
    make_database(&home_db, false, true, false).unwrap();
    let mut variables = BTreeMap::new();
    variables.insert(
        "ZCODE_HOME".to_string(),
        home_root.to_string_lossy().to_string(),
    );
    let env = HostEnvironment::new(dir.path().to_path_buf(), variables);
    let home_installation = adapter.discover(&env, &PathOverrides::default());
    assert_eq!(home_installation.status, InstallationStatus::Available);
    assert_eq!(
        home_installation.location_source,
        LocationSource::Environment
    );
    assert_eq!(
        home_installation.store_path.as_deref(),
        Some(home_db.to_string_lossy().as_ref())
    );

    let other_db = dir.path().join("other.sqlite");
    Connection::open(&other_db)
        .unwrap()
        .execute_batch("CREATE TABLE other (id INTEGER)")
        .unwrap();
    let overrides = PathOverrides {
        zcode_database: Some(other_db.to_string_lossy().to_string()),
        ..Default::default()
    };
    let unrecognised = adapter.discover(&environment(dir.path()), &overrides);
    assert_eq!(
        unrecognised.status,
        InstallationStatus::Unreadable {
            reason: "Unrecognised schema".to_string()
        }
    );
    assert_eq!(
        unrecognised.detail,
        "The database has no session, message and part tables."
    );

    let missing_dir = TempDir::new().unwrap();
    let missing_adapter = ZCodeAdapter::new(environment(missing_dir.path()));
    let missing =
        missing_adapter.discover(&environment(missing_dir.path()), &PathOverrides::default());
    assert_eq!(missing.status, InstallationStatus::NotFound);
    assert_eq!(missing.location_source, LocationSource::DefaultLocation);
    assert!(missing.detail.contains("No ZCode database found. Checked:"));
}

#[test]
fn scan_skips_deleted_sessions_and_hidden_task_types() {
    let dir = TempDir::new().unwrap();
    let database = default_database(dir.path());
    make_database(&database, true, true, true).unwrap();
    insert_session(
        &database,
        DELETED_SESSION_ID,
        "Deleted",
        "interactive",
        None,
        Some(1_700_000_100_000),
    )
    .unwrap();
    insert_session(
        &database,
        FORK_SESSION_ID,
        "Fork",
        "fork",
        Some(MAIN_SESSION_ID),
        None,
    )
    .unwrap();
    insert_session(
        &database,
        WORKFLOW_SESSION_ID,
        "Workflow",
        "workflow_parent",
        None,
        None,
    )
    .unwrap();
    insert_session(
        &database,
        SIDE_CHAT_SESSION_ID,
        "Side chat",
        "selection_side_chat",
        Some(MAIN_SESSION_ID),
        None,
    )
    .unwrap();
    insert_session(
        &database,
        HIDDEN_SESSION_ID,
        "Hidden",
        "internal_task",
        None,
        None,
    )
    .unwrap();

    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let installation = adapter.discover(&environment(dir.path()), &PathOverrides::default());
    let outcome = adapter
        .scan(&environment(dir.path()), &installation, &[], None)
        .unwrap();
    let by_id: BTreeMap<&str, &SessionSummary> = outcome
        .sessions
        .iter()
        .map(|session| (session.original_id.as_str(), session))
        .collect();
    assert_eq!(outcome.sessions.len(), 5);
    assert!(!by_id.contains_key(DELETED_SESSION_ID));
    assert!(!by_id.contains_key(HIDDEN_SESSION_ID));

    let main = by_id[MAIN_SESSION_ID];
    assert!(!main.is_subagent);
    assert_eq!(main.parent_session_id, None);

    let child = by_id[CHILD_SESSION_ID];
    assert!(child.is_subagent);
    assert_eq!(
        child.parent_session_id.as_deref(),
        Some(format!("zcode:{MAIN_SESSION_ID}").as_str())
    );
    assert_eq!(child.subagent_type.as_deref(), Some("subagent_child"));

    let fork = by_id[FORK_SESSION_ID];
    assert!(!fork.is_subagent);
    assert_eq!(
        fork.parent_session_id.as_deref(),
        Some(format!("zcode:{MAIN_SESSION_ID}").as_str())
    );

    let workflow = by_id[WORKFLOW_SESSION_ID];
    assert!(!workflow.is_subagent);

    let side_chat = by_id[SIDE_CHAT_SESSION_ID];
    assert!(side_chat.is_subagent);
    assert_eq!(
        side_chat.parent_session_id.as_deref(),
        Some(format!("zcode:{MAIN_SESSION_ID}").as_str())
    );
    assert_eq!(
        side_chat.subagent_type.as_deref(),
        Some("selection_side_chat")
    );

    let no_deleted_dir = TempDir::new().unwrap();
    let no_deleted_db = default_database(no_deleted_dir.path());
    make_database(&no_deleted_db, true, true, false).unwrap();
    let adapter = ZCodeAdapter::new(environment(no_deleted_dir.path()));
    let installation = adapter.discover(
        &environment(no_deleted_dir.path()),
        &PathOverrides::default(),
    );
    let outcome = adapter
        .scan(
            &environment(no_deleted_dir.path()),
            &installation,
            &[],
            None,
        )
        .unwrap();
    assert_eq!(outcome.sessions.len(), 2);
}

#[test]
fn page_maps_tool_calls_results_models_and_parts() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, true, true, false).unwrap();
    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let mut session = source_session(AgentKind::Zcode, MAIN_SESSION_ID, PROJECT_PATH, "Fixture");
    session.source_path = Some(database.to_string_lossy().to_string());

    let page = adapter.page(&session, 0, 10).unwrap();
    assert_eq!(
        page.messages.iter().map(|m| m.role).collect::<Vec<_>>(),
        vec![MessageRole::User, MessageRole::Assistant]
    );
    assert_eq!(page.next_offset, None);
    let assistant = &page.messages[1];
    assert_eq!(assistant.model.as_deref(), Some("test/test-model"));
    let call = assistant
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call),
            _ => None,
        })
        .unwrap();
    assert_eq!(call.name, "bash");
    assert_eq!(call.id.as_deref(), Some("call_1"));
    assert_eq!(
        call.input.get("command").and_then(|v| v.as_str()),
        Some("ls")
    );
    assert_eq!(call.status.as_deref(), Some("completed"));
    let result = assistant
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result),
            _ => None,
        })
        .unwrap();
    assert_eq!(result.call_id.as_deref(), Some("call_1"));
    assert_eq!(result.output, "file.txt");
    assert!(!result.is_error);
    let user = &page.messages[0];
    assert!(
        user.content_parts
            .contains(&ContentPart::text("List the files"))
    );
    assert!(user.metadata.contains_key("time"));
    assert!(!user.metadata.contains_key("role"));
}

#[test]
fn page_orders_by_sequence_filters_roles_paginates_and_reports_issues() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, false, false).unwrap();
    insert_session(
        &database,
        MAIN_SESSION_ID,
        "Ordered",
        "interactive",
        None,
        None,
    )
    .unwrap();
    insert_message(
        &database,
        "msg_late",
        MAIN_SESSION_ID,
        2,
        r#"{"role":"assistant","modelId":"camel-model","providerId":"camel-provider"}"#,
    )
    .unwrap();
    insert_message(
        &database,
        "msg_early",
        MAIN_SESSION_ID,
        1,
        r#"{"role":"user"}"#,
    )
    .unwrap();
    insert_message(
        &database,
        "msg_system",
        MAIN_SESSION_ID,
        0,
        r#"{"role":"system"}"#,
    )
    .unwrap();
    insert_message(&database, "msg_bad", MAIN_SESSION_ID, 3, "not-json").unwrap();
    insert_part(
        &database,
        "part_early",
        "msg_early",
        MAIN_SESSION_ID,
        1,
        r#"{"type":"text","text":"Second visually"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_early_first",
        "msg_early",
        MAIN_SESSION_ID,
        0,
        r#"{"type":"text","text":"First"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_other_session",
        "msg_early",
        CHILD_SESSION_ID,
        2,
        r#"{"type":"text","text":"Wrong session"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_late",
        "msg_late",
        MAIN_SESSION_ID,
        0,
        r#"{"type":"text","text":"Camel reply"}"#,
    )
    .unwrap();

    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let mut session = source_session(AgentKind::Zcode, MAIN_SESSION_ID, PROJECT_PATH, "Ordered");
    session.source_path = Some(database.to_string_lossy().to_string());
    let page = adapter.page(&session, 0, 10).unwrap();
    assert_eq!(
        page.messages
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["msg_early", "msg_late"]
    );
    assert_eq!(
        page.messages.iter().map(|m| m.role).collect::<Vec<_>>(),
        vec![MessageRole::User, MessageRole::Assistant]
    );
    let texts: Vec<String> = page.messages[0]
        .content_parts
        .iter()
        .filter_map(|part| match part {
            ContentPart::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, vec!["First", "Second visually"]);
    assert_eq!(
        page.messages[1].model.as_deref(),
        Some("camel-provider/camel-model")
    );
    assert!(!page.messages.iter().any(|message| {
        message
            .content_parts
            .iter()
            .any(|part| matches!(part, ContentPart::Text { text } if text == "Wrong session"))
    }));

    let first_page = adapter.page(&session, 0, 1).unwrap();
    assert_eq!(first_page.messages.len(), 1);
    assert_eq!(first_page.messages[0].id, "msg_early");
    assert_eq!(first_page.next_offset, Some(1));
    let second_page = adapter.page(&session, 1, 1).unwrap();
    assert_eq!(second_page.messages.len(), 1);
    assert_eq!(second_page.messages[0].id, "msg_late");
    assert_eq!(second_page.next_offset, None);

    insert_message(
        &database,
        "msg_nested",
        CHILD_SESSION_ID,
        0,
        r#"{"role":"assistant","model":{"modelId":"nested-model","providerId":"nested-provider"}}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_nested",
        "msg_nested",
        CHILD_SESSION_ID,
        0,
        r#"{"type":"text","text":"Nested"}"#,
    )
    .unwrap();
    let mut nested_session =
        source_session(AgentKind::Zcode, CHILD_SESSION_ID, PROJECT_PATH, "Nested");
    nested_session.source_path = Some(database.to_string_lossy().to_string());
    let nested_page = adapter.page(&nested_session, 0, 10).unwrap();
    assert_eq!(
        nested_page
            .messages
            .first()
            .and_then(|m| m.model.as_deref()),
        Some("nested-provider/nested-model")
    );

    let mut missing_source =
        source_session(AgentKind::Zcode, MAIN_SESSION_ID, PROJECT_PATH, "No DB");
    missing_source.source_path = None;
    let issue_page = adapter.page(&missing_source, 0, 10).unwrap();
    assert!(issue_page.messages.is_empty());
    assert_eq!(issue_page.next_offset, None);
    assert_eq!(issue_page.issues.len(), 1);
    assert_eq!(issue_page.issues[0].kind, "no-database");
    assert_eq!(
        issue_page.issues[0].detail,
        "The session is not linked to a database path."
    );
}

#[test]
fn page_maps_reasoning_files_unknown_parts_and_tool_errors() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, true, false).unwrap();
    insert_session(
        &database,
        MAIN_SESSION_ID,
        "Parts",
        "interactive",
        None,
        None,
    )
    .unwrap();
    insert_message(
        &database,
        "msg_parts",
        MAIN_SESSION_ID,
        0,
        r#"{"role":"assistant"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_reasoning",
        "msg_parts",
        MAIN_SESSION_ID,
        0,
        r#"{"type":"reasoning","text":"thinking"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_file",
        "msg_parts",
        MAIN_SESSION_ID,
        1,
        r#"{"type":"file","filename":"/tmp/a.txt","mime":"text/plain"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_source",
        "msg_parts",
        MAIN_SESSION_ID,
        2,
        r#"{"type":"file","source":{"path":"/tmp/b.txt"}}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_url",
        "msg_parts",
        MAIN_SESSION_ID,
        3,
        r#"{"type":"file","url":"https://example.test/c"}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_error_tool",
        "msg_parts",
        MAIN_SESSION_ID,
        4,
        r#"{"type":"tool","callID":"err_call","tool":"read","state":{"status":"error","input":{"path":"x"},"error":"boom"}}"#,
    )
    .unwrap();
    insert_part(
        &database,
        "part_unknown",
        "msg_parts",
        MAIN_SESSION_ID,
        5,
        r#"{"type":"mystery","foo":1}"#,
    )
    .unwrap();

    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let mut session = source_session(AgentKind::Zcode, MAIN_SESSION_ID, PROJECT_PATH, "Parts");
    session.source_path = Some(database.to_string_lossy().to_string());
    let page = adapter.page(&session, 0, 10).unwrap();
    let message = &page.messages[0];
    assert!(message.content_parts.contains(&ContentPart::Reasoning {
        text: "thinking".into()
    }));
    assert!(message.content_parts.contains(&ContentPart::FileReference {
        file: FileReference {
            path: "/tmp/a.txt".into(),
            kind: Some("text/plain".into()),
        }
    }));
    assert!(message.content_parts.contains(&ContentPart::FileReference {
        file: FileReference {
            path: "/tmp/b.txt".into(),
            kind: None,
        }
    }));
    assert!(message.content_parts.contains(&ContentPart::FileReference {
        file: FileReference {
            path: "https://example.test/c".into(),
            kind: None,
        }
    }));
    let tool_result = message
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::ToolResult { result } => Some(result),
            _ => None,
        })
        .unwrap();
    assert_eq!(tool_result.call_id.as_deref(), Some("err_call"));
    assert_eq!(tool_result.output, "boom");
    assert!(tool_result.is_error);
    assert!(
        tool_result
            .raw
            .as_ref()
            .and_then(|raw| raw.get("status"))
            .and_then(|v| v.as_str())
            == Some("error")
    );
    let unknown = message
        .content_parts
        .iter()
        .find_map(|part| match part {
            ContentPart::Unknown { kind, raw } => Some((kind, raw)),
            _ => None,
        })
        .unwrap();
    assert_eq!(unknown.0, "mystery");
    assert_eq!(unknown.1.get("foo").and_then(|v| v.as_i64()), Some(1));
}

#[test]
fn writer_status_guards_schema_and_legacy_database_fails_closed() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, false, false).unwrap();
    let destination = ZCodeDestination::new();

    let status = destination.writer_status(&database).unwrap();
    assert!(!status.is_ready);
    assert_eq!(status.writer_version, "zcode-1");
    assert!(
        status.detail.contains("message_sequence_autofill")
            || status.detail.contains("part_sequence_autofill")
    );

    let missing = dir.path().join("missing.sqlite");
    let missing_status = destination.writer_status(&missing).unwrap();
    assert!(!missing_status.is_ready);
    assert_eq!(missing_status.writer_version, "zcode-1");
    assert!(missing_status.detail.starts_with("No ZCode database at"));

    let other = dir.path().join("other.sqlite");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE other (id INTEGER)")
        .unwrap();
    assert!(!destination.writer_status(&other).unwrap().is_ready);

    let ready_db = dir.path().join("ready.sqlite");
    make_database(&ready_db, false, true, false).unwrap();
    let ready = destination.writer_status(&ready_db).unwrap();
    assert!(ready.is_ready);
    assert_eq!(ready.detail, "ZCode tables present.");
    assert_eq!(ready.writer_version, "zcode-1");

    // Legacy schema: conversation tables exist, but the sequence columns, triggers and
    // task/title columns the writer depends on are missing.
    let legacy_db = dir.path().join("legacy.sqlite");
    {
        let conn = Connection::open(&legacy_db).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE session (
                id TEXT PRIMARY KEY,
                project_id TEXT NOT NULL,
                parent_id TEXT,
                slug TEXT NOT NULL,
                directory TEXT NOT NULL,
                title TEXT NOT NULL,
                version TEXT NOT NULL,
                time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL
            );
            CREATE TABLE message (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            CREATE TABLE part (
                id TEXT PRIMARY KEY,
                message_id TEXT NOT NULL,
                session_id TEXT NOT NULL,
                time_created INTEGER NOT NULL,
                time_updated INTEGER NOT NULL,
                data TEXT NOT NULL
            );
            INSERT INTO session VALUES ('legacy-row', 'proj_legacy', NULL, 'legacy', '/tmp/legacy', 'Legacy', 'old', 1, 1);
            "#,
        )
        .unwrap();
    }
    let legacy_status = destination.writer_status(&legacy_db).unwrap();
    assert!(!legacy_status.is_ready);
    assert!(legacy_status.detail.contains("Missing:"));
    assert!(legacy_status.detail.contains("message_sequence_autofill"));
    assert!(legacy_status.detail.contains("session.task_type"));

    let source = source_session(
        AgentKind::ClaudeCode,
        "legacy-origin",
        PROJECT_PATH,
        "Legacy write",
    );
    let messages = vec![user_message("u1", &source.id, 0, "Hello")];
    let writer = ZCodeWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: source,
                messages,
                parent_target_id: None,
            }],
            &legacy_db,
            &BTreeSet::new(),
        )
        .unwrap();
    let error = writer.apply(&prepared, &legacy_db).unwrap_err();
    assert!(error.to_string().contains("Missing:"));
    let conn = Connection::open(&legacy_db).unwrap();
    let sessions: i64 = conn
        .query_row("SELECT COUNT(*) FROM session", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        sessions, 1,
        "failed legacy write must not modify the destination"
    );
    let messages_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM message", [], |row| row.get(0))
        .unwrap();
    assert_eq!(messages_count, 0);
}

#[test]
fn write_then_read_roundtrip_with_destination_access() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, true, false).unwrap();

    let mut source = source_session(
        AgentKind::ClaudeCode,
        "origin-roundtrip",
        PROJECT_PATH,
        "Roundtrip",
    );
    source.created_at = Some(timestamp(1_700_000_000));
    source.updated_at = Some(timestamp(1_700_000_060));
    source.message_count = 2;

    let messages = vec![
        user_message(&format!("u1"), &source.id, 0, "List the files"),
        Message {
            id: "a1".to_string(),
            session_id: source.id.clone(),
            ordinal: 1,
            role: MessageRole::Assistant,
            timestamp: Some(timestamp(1_700_000_002)),
            model: Some("test-model".to_string()),
            content_parts: vec![
                ContentPart::text("Running."),
                ContentPart::ToolCall {
                    call: ToolCall {
                        id: Some("t1".to_string()),
                        name: "bash".to_string(),
                        input: serde_json::json!({ "command": "ls" }),
                        status: None,
                    },
                },
                ContentPart::ToolResult {
                    result: ToolResult {
                        call_id: Some("t1".to_string()),
                        output: "file.txt".to_string(),
                        is_error: false,
                        raw: None,
                    },
                },
            ],
            metadata: BTreeMap::new(),
        },
    ];

    let writer = ZCodeWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: source.clone(),
                messages,
                parent_target_id: None,
            }],
            &database,
            &BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(prepared.counts.user_messages, 1);
    assert_eq!(prepared.counts.tool_calls, 1);
    assert_eq!(prepared.counts.messages, 2);
    assert_eq!(prepared.counts.sessions, 1);
    assert!(prepared.counts.parts > 1);
    let target_id = prepared
        .target_id_by_origin
        .get(&source.original_id)
        .cloned()
        .unwrap();
    assert!(target_id.starts_with("sess_"));

    let receipt = writer.apply(&prepared, &database).unwrap();
    assert!(receipt.created_paths.is_empty());

    let destination = ZCodeDestination::new();
    assert!(
        destination
            .session_ids(&database)
            .unwrap()
            .contains(&target_id)
    );
    let counts = destination.counts(&target_id, &database).unwrap();
    assert_eq!(counts.messages, 2);
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 1);
    assert_eq!(destination.integrity_check(&database).unwrap(), "ok");
    assert!(
        destination
            .existing_project_ids(&database)
            .unwrap()
            .contains(PROJECT_ID)
    );

    let origins = destination.origin_map(&database).unwrap();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].target_session_id, target_id);
    assert_eq!(origins[0].origin_id, "origin-roundtrip");
    assert_eq!(origins[0].origin_agent, Some(AgentKind::ClaudeCode));
    assert_eq!(origins[0].title, "Roundtrip");
    assert_eq!(origins[0].parent_target_session_id, None);
    assert_eq!(origins[0].origin_parent_id, None);
    assert_eq!(
        destination.target_session_id(AgentKind::ClaudeCode, "origin-roundtrip"),
        target_id
    );

    let adapter = ZCodeAdapter::new(environment(dir.path()));
    let mut written = source_session(AgentKind::Zcode, &target_id, PROJECT_PATH, "Roundtrip");
    written.source_path = Some(database.to_string_lossy().to_string());
    let page = adapter.page(&written, 0, 10).unwrap();
    assert_eq!(
        page.messages.iter().map(|m| m.role).collect::<Vec<_>>(),
        vec![MessageRole::User, MessageRole::Assistant]
    );
    assert!(
        page.messages[0]
            .content_parts
            .contains(&ContentPart::text("List the files"))
    );
    let assistant = page
        .messages
        .iter()
        .find(|message| message.role == MessageRole::Assistant)
        .unwrap();
    assert_eq!(assistant.model.as_deref(), Some("test-model"));
    assert!(assistant.content_parts.iter().any(|part| {
        matches!(part, ContentPart::ToolCall { call } if call.name == "bash" && call.id.as_deref() == Some("t1"))
    }));
    assert!(assistant.content_parts.iter().any(|part| {
        matches!(part, ContentPart::ToolResult { result } if result.output == "file.txt")
    }));

    let conn = Connection::open(&database).unwrap();
    let part_ids: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT id FROM part WHERE session_id = ?1 ORDER BY sequence, id")
            .unwrap();
        let mapped = stmt
            .query_map(params![target_id], |row| row.get(0))
            .unwrap();
        mapped.map(|row| row.unwrap()).collect()
    };
    assert!(part_ids.len() > 1);
    let mut sorted = part_ids.clone();
    sorted.sort();
    assert_eq!(part_ids, sorted);

    let first_message_data: String = conn
        .query_row(
            "SELECT data FROM message WHERE session_id = ?1 AND json_extract(data, '$.role') = 'user'",
            params![target_id],
            |row| row.get(0),
        )
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&first_message_data).unwrap();
    let origin = &data["metadata"]["berth_origin"];
    assert_eq!(origin["agent"].as_str(), Some("claude-code"));
    assert_eq!(origin["id"].as_str(), Some("origin-roundtrip"));
    assert_eq!(
        data["metadata"]["claude_code_origin"].as_str(),
        Some("origin-roundtrip")
    );
}

#[test]
fn writer_duplicate_detection_state_signature_and_parent_links() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, true, false).unwrap();
    let writer = ZCodeWriter::new();
    let destination = ZCodeDestination::new();
    let before_signature = destination.state_signature(&database).unwrap();
    assert_eq!(before_signature.len(), 64);

    let main = {
        let mut s = source_session(AgentKind::ClaudeCode, "parent-1", PROJECT_PATH, "Parent");
        s.created_at = Some(timestamp(1_700_000_000));
        s.updated_at = Some(timestamp(1_700_000_010));
        s
    };
    let child = {
        let mut s = source_session(AgentKind::ClaudeCode, "child-1", PROJECT_PATH, "Child");
        s.parent_session_id = Some(main.id.clone());
        s.is_subagent = true;
        s.created_at = Some(timestamp(1_700_000_020));
        s.updated_at = Some(timestamp(1_700_000_030));
        s
    };
    let parent_target = destination.target_session_id(AgentKind::ClaudeCode, &main.original_id);
    let prepared = writer
        .prepare(
            &[
                WriterInput {
                    session: main.clone(),
                    messages: vec![user_message("m1", &main.id, 0, "Parent prompt")],
                    parent_target_id: None,
                },
                WriterInput {
                    session: child.clone(),
                    messages: vec![user_message("c1", &child.id, 0, "Child prompt")],
                    parent_target_id: Some(parent_target.clone()),
                },
            ],
            &database,
            &BTreeSet::new(),
        )
        .unwrap();
    writer.apply(&prepared, &database).unwrap();

    let origins = destination.origin_map(&database).unwrap();
    assert_eq!(origins.len(), 2);
    let child_origin = origins
        .iter()
        .find(|record| record.origin_id == "child-1")
        .unwrap();
    assert_eq!(
        child_origin.parent_target_session_id.as_deref(),
        Some(parent_target.as_str())
    );
    assert_eq!(child_origin.origin_parent_id.as_deref(), Some("parent-1"));
    let child_row = Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT parent_id, task_type FROM session WHERE id = ?1",
            params![child_origin.target_session_id],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?)),
        )
        .unwrap();
    assert_eq!(child_row.0.as_deref(), Some(parent_target.as_str()));
    assert_eq!(child_row.1, "subagent_child");

    let after_signature = destination.state_signature(&database).unwrap();
    assert_ne!(before_signature, after_signature);

    let first_target = prepared
        .target_id_by_origin
        .get("parent-1")
        .cloned()
        .unwrap();
    let second = writer
        .prepare(
            &[WriterInput {
                session: main.clone(),
                messages: vec![user_message("m1", &main.id, 0, "Parent prompt")],
                parent_target_id: None,
            }],
            &database,
            &destination.existing_project_ids(&database).unwrap(),
        )
        .unwrap();
    assert_eq!(
        second.target_id_by_origin.get("parent-1").cloned(),
        Some(first_target)
    );
    writer.apply(&second, &database).unwrap();
    assert_eq!(destination.session_ids(&database).unwrap().len(), 2);
    assert_eq!(destination.origin_map(&database).unwrap().len(), 2);
}

#[test]
fn writer_reports_skipped_records_and_rolls_back_failed_writes() {
    let dir = TempDir::new().unwrap();
    let database = dir.path().join("db.sqlite");
    make_database(&database, false, true, false).unwrap();
    let writer = ZCodeWriter::new();
    let destination = ZCodeDestination::new();

    let mut source = source_session(
        AgentKind::ClaudeCode,
        "origin-skip",
        PROJECT_PATH,
        "Skipped",
    );
    source.created_at = Some(timestamp(1_700_000_000));
    let messages = vec![
        user_message("u1", &source.id, 0, "Hello"),
        Message {
            id: "s1".to_string(),
            session_id: source.id.clone(),
            ordinal: 1,
            role: MessageRole::System,
            timestamp: None,
            model: None,
            content_parts: vec![ContentPart::text("system")],
            metadata: BTreeMap::new(),
        },
        Message {
            id: "u2".to_string(),
            session_id: source.id.clone(),
            ordinal: 2,
            role: MessageRole::User,
            timestamp: None,
            model: None,
            content_parts: vec![
                ContentPart::ToolResult {
                    result: ToolResult {
                        call_id: Some("call-x".to_string()),
                        output: "done".to_string(),
                        is_error: false,
                        raw: None,
                    },
                },
                ContentPart::FileReference {
                    file: FileReference {
                        path: "/tmp/x".into(),
                        kind: None,
                    },
                },
            ],
            metadata: BTreeMap::new(),
        },
    ];
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: source.clone(),
                messages,
                parent_target_id: None,
            }],
            &database,
            &BTreeSet::new(),
        )
        .unwrap();
    assert_eq!(prepared.counts.user_messages, 1);
    assert_eq!(prepared.counts.messages, 1);
    assert_eq!(prepared.skipped.get("system message").copied(), Some(1));
    assert_eq!(prepared.skipped.get("file reference").copied(), Some(1));

    let duplicate_source = source.clone();
    let duplicate_prepared = writer
        .prepare(
            &[
                WriterInput {
                    session: source.clone(),
                    messages: vec![user_message("a", &source.id, 0, "A")],
                    parent_target_id: None,
                },
                WriterInput {
                    session: duplicate_source.clone(),
                    messages: vec![user_message("b", &duplicate_source.id, 0, "B")],
                    parent_target_id: None,
                },
            ],
            &database,
            &BTreeSet::new(),
        )
        .unwrap();
    assert!(writer.apply(&duplicate_prepared, &database).is_err());
    assert!(destination.session_ids(&database).unwrap().is_empty());
    assert_eq!(destination.integrity_check(&database).unwrap(), "ok");

    assert!(
        writer
            .apply(&prepared, &dir.path().join("missing.sqlite"))
            .is_err()
    );
}
