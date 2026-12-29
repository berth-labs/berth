use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde_json::json;
use berth_core::agents::antigravity::{
    AntigravityAdapter, AntigravityDestination, AntigravityWriter, ProtobufField, ProtobufValue,
    ProtobufWire,
};
use berth_core::agents::AgentAdapter;
use berth_core::environment::HostEnvironment;
use berth_core::migration::{
    BackupKind, DestinationAccess, DestinationWriter, WriterInput,
};
use berth_core::models::*;
use berth_core::util::sha256_file;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn env(home: &Path) -> HostEnvironment {
    HostEnvironment::isolated(home.to_path_buf())
}

fn ts(seconds: i64) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(seconds, 0).expect("valid timestamp")
}

fn write_lines(path: &Path, lines: &[&str]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent");
    }
    let body = format!("{}\n", lines.join("\n"));
    std::fs::write(path, body).expect("write lines");
}

fn write_transcript(root: &Path, id: &str, lines: &[&str]) {
    let logs = root.join("brain").join(id).join(".system_generated").join("logs");
    std::fs::create_dir_all(&logs).expect("create logs");
    write_lines(&logs.join("transcript_full.jsonl"), lines);
}

#[derive(Clone)]
struct SummaryRow {
    conversation_id: String,
    title: String,
    preview: String,
    workspace_uris: String,
    last_modified_time: Option<String>,
    step_count: i64,
    nesting_depth: i64,
    agent_name: String,
    parent_conversation_id: Option<String>,
}

impl Default for SummaryRow {
    fn default() -> Self {
        Self {
            conversation_id: String::new(),
            title: String::new(),
            preview: String::new(),
            workspace_uris: "[]".to_string(),
            last_modified_time: None,
            step_count: 0,
            nesting_depth: 0,
            agent_name: String::new(),
            parent_conversation_id: None,
        }
    }
}

fn write_summaries_database(path: &Path, rows: &[SummaryRow]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create summaries parent");
    }
    let conn = Connection::open(path).expect("open summaries");
    conn.execute_batch(
        "CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT,
            preview TEXT,
            step_count INTEGER,
            last_modified_time TEXT,
            workspace_uris TEXT,
            agent_name TEXT,
            parent_conversation_id TEXT,
            nesting_depth INTEGER,
            raw_summary BLOB
        );",
    )
    .expect("create summaries table");
    for row in rows {
        conn.execute(
            "INSERT INTO conversation_summaries
                (conversation_id, title, preview, step_count, last_modified_time, workspace_uris,
                 agent_name, parent_conversation_id, nesting_depth, raw_summary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL)",
            rusqlite::params![
                row.conversation_id,
                row.title,
                row.preview,
                row.step_count,
                row.last_modified_time,
                row.workspace_uris,
                row.agent_name,
                row.parent_conversation_id,
                row.nesting_depth,
            ],
        )
        .expect("insert summary row");
    }
}

fn write_steps_only_database(url: &Path, prompt: &str, tool_name: &str) {
    if let Some(parent) = url.parent() {
        std::fs::create_dir_all(parent).expect("create conversations dir");
    }
    let user_payload = ProtobufWire::encode(&[
        ProtobufField::new(1, ProtobufValue::Varint(14)),
        ProtobufField::new(
            5,
            ProtobufValue::LengthDelimited(ProtobufWire::encode(&[
                ProtobufField::new(1, ProtobufValue::Varint(50)),
                ProtobufField::new(2, ProtobufValue::Varint(0)),
            ])),
        ),
        ProtobufField::new(
            19,
            ProtobufValue::LengthDelimited(ProtobufWire::encode(&[ProtobufField::new(
                2,
                ProtobufValue::LengthDelimited(prompt.as_bytes().to_vec()),
            )])),
        ),
    ]);
    let tool_payload = ProtobufWire::encode(&[
        ProtobufField::new(1, ProtobufValue::Varint(9)),
        ProtobufField::new(4, ProtobufValue::LengthDelimited(b"c1".to_vec())),
    ]);
    let metadata = json!({
        "call_id": "c1",
        "tool_name": tool_name,
        "argumentsJson": "{\"path\":\"/tmp/x\"}"
    })
    .to_string();
    let conn = Connection::open(url).expect("open steps database");
    conn.execute_batch(
        "CREATE TABLE steps (
            idx INTEGER PRIMARY KEY,
            step_type INTEGER,
            status INTEGER,
            metadata BLOB,
            step_payload BLOB
        );",
    )
    .expect("create steps table");
    conn.execute(
        "INSERT INTO steps (idx, step_type, status, metadata, step_payload) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![0i64, 14i64, 1i64, Option::<Vec<u8>>::None, user_payload.as_slice()],
    )
    .expect("insert user step");
    conn.execute(
        "INSERT INTO steps (idx, step_type, status, metadata, step_payload) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![1i64, 9i64, 1i64, metadata.into_bytes(), tool_payload.as_slice()],
    )
    .expect("insert tool step");
}

fn write_typed_database(url: &Path, trajectory_type: i64, prompt: &str) {
    write_steps_only_database(url, prompt, "Read");
    let conn = Connection::open(url).expect("open typed database");
    conn.execute_batch(
        "CREATE TABLE trajectory_meta (
            trajectory_id TEXT,
            cascade_id TEXT,
            trajectory_type INTEGER,
            source INTEGER
        );",
    )
    .expect("create trajectory_meta");
    let id = url
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();
    conn.execute(
        "INSERT INTO trajectory_meta (trajectory_id, cascade_id, trajectory_type, source) VALUES (?1, ?2, ?3, 17)",
        rusqlite::params![id, id, trajectory_type],
    )
    .expect("insert typed meta");
}

fn ad_install(home: &Path, directory: &str) -> PathBuf {
    let path = home.join(".gemini").join(directory);
    std::fs::create_dir_all(&path).expect("create product root");
    path
}

fn session_for(origin: &str, title: &str, project_path: &str) -> SessionSummary {
    let mut session = SessionSummary::new(
        AgentKind::ClaudeCode,
        origin.to_string(),
        "p".to_string(),
        project_path.to_string(),
        title.to_string(),
    );
    session.created_at = Some(ts(1_700_000_000));
    session.updated_at = Some(ts(1_700_000_010));
    session
}

#[test]
fn test_antigravity_roundtrip_varint_length_delimited_and_nested_messages() {
    let nested = ProtobufWire::encode(&[
        ProtobufField::new(1, ProtobufValue::Varint(1_700_000_000)),
        ProtobufField::new(2, ProtobufValue::Varint(42)),
    ]);
    let encoded = ProtobufWire::encode(&[
        ProtobufField::new(1, ProtobufValue::Varint(14)),
        ProtobufField::new(5, ProtobufValue::LengthDelimited(nested)),
        ProtobufField::new(
            19,
            ProtobufValue::LengthDelimited(ProtobufWire::encode(&[ProtobufField::new(
                2,
                ProtobufValue::LengthDelimited(b"Build the importer".to_vec()),
            )])),
        ),
    ]);

    let fields = ProtobufWire::decode(&encoded);
    assert_eq!(ProtobufWire::first_varint(&fields, 1), Some(14));
    let stamp = ProtobufWire::nested(&fields, 5);
    assert_eq!(ProtobufWire::first_varint(&stamp, 1), Some(1_700_000_000));
    assert_eq!(ProtobufWire::first_varint(&stamp, 2), Some(42));
    assert_eq!(
        ProtobufWire::first_string(&ProtobufWire::nested(&fields, 19), 2),
        Some("Build the importer".to_string())
    );
}

#[test]
fn test_antigravity_unknown_fields_are_skipped_without_crashing() {
    let mut encoded = ProtobufWire::encode(&[
        ProtobufField::new(1, ProtobufValue::Varint(15)),
        ProtobufField::new(99, ProtobufValue::LengthDelimited(b"ignore-me".to_vec())),
        ProtobufField::new(2, ProtobufValue::LengthDelimited(b"Visible prose".to_vec())),
        ProtobufField::new(100, ProtobufValue::Fixed32(7)),
        ProtobufField::new(101, ProtobufValue::Fixed64(9)),
    ]);
    encoded.extend_from_slice(&[0xFF, 0xFF, 0x01]);

    let fields = ProtobufWire::decode(&encoded);
    assert_eq!(ProtobufWire::first_varint(&fields, 1), Some(15));
    assert_eq!(ProtobufWire::first_string(&fields, 2), Some("Visible prose".to_string()));
    assert!(ProtobufWire::decode(&[0x80]).is_empty());
    assert!(ProtobufWire::harvest_strings(&[]).is_empty());
}

#[test]
fn test_antigravity_write_conversation_roundtrips_prompts_and_tool_names() {
    let home = TempDir::new().expect("tempdir");
    let conversations = home.path().join(".gemini/antigravity/conversations");
    std::fs::create_dir_all(&conversations).expect("create conversations");

    let mut session = session_for("origin-main", "Importer work", "/Users/test/ag-app");
    session.message_count = 3;
    session.tool_call_count = 1;
    let mut user = Message {
        id: format!("{}:0", session.id),
        session_id: session.id.clone(),
        ordinal: 0,
        role: MessageRole::User,
        timestamp: Some(ts(1_700_000_001)),
        model: None,
        content_parts: vec![ContentPart::Text { text: "Build the importer".to_string() }],
        metadata: BTreeMap::new(),
    };
    user.ordinal = 0;
    let assistant = Message {
        id: format!("{}:1", session.id),
        session_id: session.id.clone(),
        ordinal: 1,
        role: MessageRole::Assistant,
        timestamp: Some(ts(1_700_000_002)),
        model: None,
        content_parts: vec![
            ContentPart::Text { text: "Listing files.".to_string() },
            ContentPart::ToolCall {
                call: ToolCall {
                    id: Some("call-1".to_string()),
                    name: "Bash".to_string(),
                    input: json!({"command": "ls"}),
                    status: None,
                },
            },
        ],
        metadata: BTreeMap::new(),
    };
    let result = Message {
        id: format!("{}:2", session.id),
        session_id: session.id.clone(),
        ordinal: 2,
        role: MessageRole::User,
        timestamp: Some(ts(1_700_000_003)),
        model: None,
        content_parts: vec![ContentPart::ToolResult {
            result: ToolResult {
                call_id: Some("call-1".to_string()),
                output: "file.txt".to_string(),
                is_error: false,
                raw: None,
            },
        }],
        metadata: BTreeMap::new(),
    };
    let messages = vec![user.clone(), assistant, result];

    let writer = AntigravityWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: session.clone(),
                messages: messages.clone(),
                parent_target_id: None,
            }],
            &conversations,
            &BTreeSet::new(),
        )
        .expect("prepare");
    let target_id = prepared
        .target_id_by_origin
        .get("origin-main")
        .cloned()
        .expect("target id");
    assert!(!conversations.join(format!("{}.db", target_id)).exists(), "prepare must stay in memory");
    assert_eq!(prepared.counts.sessions, 1);
    assert_eq!(prepared.counts.messages, 2);
    assert_eq!(prepared.counts.user_messages, 1);
    assert_eq!(prepared.counts.tool_calls, 1);
    assert_eq!(prepared.counts.parts, 4);

    let receipt = writer.apply(&prepared, &conversations).expect("apply");
    assert_eq!(
        receipt.created_paths.iter().filter(|path| path.ends_with(".db")).count(),
        1
    );

    let adapter = AntigravityAdapter::new(env(home.path()));
    let installation = adapter.discover(&env(home.path()), &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    assert_eq!(
        installation.store_path.as_deref().map(Path::new),
        Some(home.path().join(".gemini/antigravity").as_path())
    );

    let outcome = adapter
        .scan(&env(home.path()), &installation, &[], None)
        .expect("scan");
    let scanned = outcome.sessions.first().expect("scanned session");
    assert_eq!(scanned.title, "Importer work");
    assert_eq!(scanned.project_path, "/Users/test/ag-app");
    assert_eq!(scanned.original_id, target_id);

    let page = adapter.page(scanned, 0, 50).expect("page");
    assert!(page.messages.iter().any(|message| {
        message.role == MessageRole::User
            && message.content_parts.contains(&ContentPart::Text {
                text: "Build the importer".to_string(),
            })
    }));
    let tool_names: Vec<String> = page
        .messages
        .iter()
        .flat_map(|message| message.content_parts.iter())
        .filter_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(tool_names, vec!["Bash".to_string()]);

    let fingerprint = adapter
        .fingerprint(scanned)
        .expect("fingerprint")
        .expect("fingerprint present");
    let source_path = scanned.source_path.clone().expect("source path");
    assert_eq!(fingerprint.sha256, sha256_file(Path::new(&source_path)).expect("sha"));
}

#[test]
fn test_antigravity_scan_and_parse_without_trajectory_meta_and_reuses_state() {
    let home = TempDir::new().expect("tempdir");
    let conversations = home.path().join(".gemini/antigravity/conversations");
    std::fs::create_dir_all(&conversations).expect("create conversations");
    let uuid = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    write_steps_only_database(
        &conversations.join(format!("{}.db", uuid)),
        "Live prompt without meta",
        "Read",
    );

    let adapter = AntigravityAdapter::new(env(home.path()));
    let installation = adapter.discover(&env(home.path()), &PathOverrides::default());
    let progress_log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = progress_log.clone();
    let progress = move |value: ScanProgress| log.lock().expect("lock").push(value);
    let outcome = adapter
        .scan(&env(home.path()), &installation, &[], Some(&progress))
        .expect("scan");
    let session = outcome.sessions.first().expect("session");
    assert_eq!(session.original_id, uuid);
    assert_eq!(session.title, "Live prompt without meta");
    assert_eq!(session.project_path, "/");
    assert_eq!(
        session.metadata.get("hasTrajectoryMeta"),
        Some(&serde_json::Value::Bool(false))
    );
    let progress_values = progress_log.lock().expect("lock").clone();
    assert_eq!(progress_values.first().map(|p| p.completed), Some(0));
    assert_eq!(progress_values.last().map(|p| p.completed), Some(1));

    let page = adapter.page(session, 0, 20).expect("page");
    assert!(page.messages.iter().any(|message| message.content_parts.contains(&ContentPart::Text {
        text: "Live prompt without meta".to_string(),
    })));
    let names: Vec<String> = page
        .messages
        .iter()
        .flat_map(|message| message.content_parts.iter())
        .filter_map(|part| match part {
            ContentPart::ToolCall { call } => Some(call.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec!["Read".to_string()]);

    let second = adapter
        .scan(&env(home.path()), &installation, &outcome.source_states, None)
        .expect("second scan");
    assert_eq!(second.files_reused, 1);
    assert_eq!(second.files_scanned, 0);
    assert_eq!(second.sessions.len(), 1);
    assert_eq!(second.sessions[0].title, "Live prompt without meta");
}

#[test]
fn test_antigravity_origin_map_records_parent_link() {
    let home = TempDir::new().expect("tempdir");
    let conversations = home.path().join(".gemini/antigravity/conversations");
    std::fs::create_dir_all(&conversations).expect("create conversations");

    let mut main = session_for("origin-main", "Main", "/Users/test/ag-app");
    main.created_at = Some(ts(10));
    main.updated_at = Some(ts(11));
    let mut child = session_for("origin-child", "Helper", "/Users/test/ag-app");
    child.parent_session_id = Some(main.id.clone());
    child.is_subagent = true;
    child.created_at = Some(ts(12));
    child.updated_at = Some(ts(13));

    let destination = AntigravityDestination::new();
    let parent_target = destination.target_session_id(AgentKind::ClaudeCode, &main.original_id);
    let writer = AntigravityWriter::new();
    let prepared = writer
        .prepare(
            &[
                WriterInput {
                    session: main.clone(),
                    messages: vec![Message {
                        id: "m:0".to_string(),
                        session_id: main.id.clone(),
                        ordinal: 0,
                        role: MessageRole::User,
                        timestamp: None,
                        model: None,
                        content_parts: vec![ContentPart::Text { text: "Main prompt".to_string() }],
                        metadata: BTreeMap::new(),
                    }],
                    parent_target_id: None,
                },
                WriterInput {
                    session: child.clone(),
                    messages: vec![Message {
                        id: "c:0".to_string(),
                        session_id: child.id.clone(),
                        ordinal: 0,
                        role: MessageRole::User,
                        timestamp: None,
                        model: None,
                        content_parts: vec![ContentPart::Text { text: "Child prompt".to_string() }],
                        metadata: BTreeMap::new(),
                    }],
                    parent_target_id: Some(parent_target.clone()),
                },
            ],
            &conversations,
            &BTreeSet::new(),
        )
        .expect("prepare");
    writer.apply(&prepared, &conversations).expect("apply");

    let origins = destination.origin_map(&conversations).expect("origin map");
    let origin_ids: BTreeSet<String> = origins.iter().map(|record| record.origin_id.clone()).collect();
    assert_eq!(
        origin_ids,
        BTreeSet::from(["origin-main".to_string(), "origin-child".to_string()])
    );
    let child_origin = origins
        .iter()
        .find(|record| record.origin_id == "origin-child")
        .expect("child origin");
    assert_eq!(child_origin.origin_parent_id.as_deref(), Some("origin-main"));
    assert_eq!(child_origin.parent_target_session_id.as_deref(), Some(parent_target.as_str()));
    assert_eq!(child_origin.origin_agent, Some(AgentKind::ClaudeCode));

    let target_main = prepared.target_id_by_origin.get("origin-main").cloned().expect("main id");
    let ids = destination.session_ids(&conversations).expect("session ids");
    assert!(ids.contains(&target_main));
    assert_eq!(ids.len(), 2);
    let projects = destination.existing_project_ids(&conversations).expect("projects");
    assert!(projects.contains(&ProjectSummary::project_id("/Users/test/ag-app")));
    assert_eq!(destination.integrity_check(&conversations).expect("integrity"), "ok");
    let counts = destination.counts(&target_main, &conversations).expect("counts");
    assert_eq!(counts.messages, 1);
    assert_eq!(counts.user_prompts, 1);
    assert_eq!(counts.tool_calls, 0);
    let signature = destination.state_signature(&conversations).expect("signature");
    assert_eq!(signature.len(), 64);
    assert_eq!(signature, destination.state_signature(&conversations).expect("signature"));
}

#[test]
fn test_antigravity_refuse_overwrite_leaves_existing_database_unchanged() {
    let home = TempDir::new().expect("tempdir");
    let conversations = home.path().join(".gemini/antigravity/conversations");
    std::fs::create_dir_all(&conversations).expect("create conversations");

    let mut session = session_for("origin-main", "Once", "/tmp/app");
    session.created_at = Some(ts(1));
    session.updated_at = Some(ts(2));
    let writer = AntigravityWriter::new();
    let prepared = writer
        .prepare(
            &[WriterInput {
                session: session.clone(),
                messages: vec![Message {
                    id: "x:0".to_string(),
                    session_id: session.id.clone(),
                    ordinal: 0,
                    role: MessageRole::User,
                    timestamp: None,
                    model: None,
                    content_parts: vec![ContentPart::Text { text: "hello".to_string() }],
                    metadata: BTreeMap::new(),
                }],
                parent_target_id: None,
            }],
            &conversations,
            &BTreeSet::new(),
        )
        .expect("prepare");
    writer.apply(&prepared, &conversations).expect("apply");
    let target_id = prepared.target_id_by_origin.get("origin-main").cloned().expect("target id");
    let file = conversations.join(format!("{}.db", target_id));
    let before = std::fs::read(&file).expect("read before");

    assert!(writer.apply(&prepared, &conversations).is_err());
    assert_eq!(std::fs::read(&file).expect("read after"), before);
    assert_eq!(
        AntigravityDestination::new().session_ids(&conversations).expect("ids"),
        BTreeSet::from([target_id])
    );
}

#[test]
fn test_antigravity_discovery_prefers_override_then_cli_then_antigravity_then_ide_then_acp() {
    let home = TempDir::new().expect("tempdir");
    let environment = env(home.path());
    let adapter = AntigravityAdapter::new(environment.clone());

    let acp = ad_install(home.path(), "antigravity-acp");
    let mut installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(acp.as_path()));

    let ide = ad_install(home.path(), "antigravity-ide");
    installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(ide.as_path()));

    let app = ad_install(home.path(), "antigravity");
    installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(app.as_path()));

    let cli = ad_install(home.path(), "antigravity-cli");
    installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(cli.as_path()));

    let override_dir = home.path().join("custom-root");
    std::fs::create_dir_all(&override_dir).expect("create override");
    installation = adapter.discover(
        &environment,
        &PathOverrides {
            antigravity_conversations: Some(override_dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    );
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(override_dir.as_path()));
    assert_eq!(installation.location_source, LocationSource::Override);

    let conversations_override = app.join("conversations");
    std::fs::create_dir_all(&conversations_override).expect("create conversations override");
    installation = adapter.discover(
        &environment,
        &PathOverrides {
            antigravity_conversations: Some(conversations_override.to_string_lossy().to_string()),
            ..Default::default()
        },
    );
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(app.as_path()));
    assert_eq!(installation.location_source, LocationSource::Override);

    let tilde_override = home.path().join("tilde-root");
    std::fs::create_dir_all(&tilde_override).expect("create tilde override");
    installation = adapter.discover(
        &environment,
        &PathOverrides {
            antigravity_conversations: Some("~/tilde-root".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(tilde_override.as_path()));
    assert_eq!(installation.location_source, LocationSource::Override);
}

#[test]
fn test_antigravity_discovery_honors_gemini_home_environment() {
    let home = TempDir::new().expect("tempdir");
    let gemini = TempDir::new().expect("gemini");
    let ide = gemini.path().join("antigravity-ide");
    std::fs::create_dir_all(&ide).expect("create ide");
    let mut variables = BTreeMap::new();
    variables.insert("GEMINI_HOME".to_string(), gemini.path().to_string_lossy().to_string());
    let environment = HostEnvironment::new(home.path().to_path_buf(), variables);
    let adapter = AntigravityAdapter::new(environment.clone());
    let installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(ide.as_path()));
    assert_eq!(installation.location_source, LocationSource::Environment);
}

#[test]
fn test_antigravity_scan_reads_summaries_and_transcript_with_paging() {
    let home = TempDir::new().expect("tempdir");
    let root = ad_install(home.path(), "antigravity-cli");
    let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    write_summaries_database(
        &root.join("conversation_summaries.db"),
        &[SummaryRow {
            conversation_id: id.to_string(),
            title: "Renamed session".to_string(),
            preview: "Build the importer".to_string(),
            workspace_uris: "[\"file:///Users/test/ag-app\"]".to_string(),
            last_modified_time: Some("2026-10-03 16:43:44.002530482+00:00".to_string()),
            step_count: 4,
            nesting_depth: 0,
            agent_name: String::new(),
            parent_conversation_id: Some(String::new()),
        }],
    );
    write_transcript(
        &root,
        id,
        &[
            r#"{"step_index":0,"type":"USER_INPUT","content":"<USER_REQUEST>\nBuild the importer\n</USER_REQUEST>\n<ADDITIONAL_METADATA>cwd</ADDITIONAL_METADATA>","created_at":"2026-10-03T16:43:40Z"}"#,
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","thinking":"Plan the work","content":"Listing files.","tool_calls":[{"name":"run_command","args":{"command":"ls"}}],"created_at":"2026-10-03T16:43:41Z","model":"model-a"}"#,
            r#"{"step_index":2,"type":"GENERIC","content":"file.txt","status":"DONE","created_at":"2026-10-03T16:43:42Z"}"#,
            r#"{"step_index":3,"type":"CHECKPOINT","content":"","input_tokens":12,"output_tokens":4,"created_at":"2026-10-03T16:43:43Z"}"#,
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","thinking":"Plan the work","content":"Listing files again.","tool_calls":[{"name":"run_command","args":{"command":"ls"}}],"created_at":"2026-10-03T16:43:41Z","model":"model-a"}"#,
        ],
    );

    let environment = env(home.path());
    let adapter = AntigravityAdapter::new(environment.clone());
    let installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.status, InstallationStatus::Available);
    let outcome = adapter.scan(&environment, &installation, &[], None).expect("scan");
    let session = outcome.sessions.first().expect("session");
    assert_eq!(session.original_id, id);
    assert_eq!(session.title, "Renamed session");
    assert_eq!(session.project_path, "/Users/test/ag-app");
    assert!(!session.is_subagent);
    assert_eq!(
        session.source_path.as_deref().map(Path::new),
        Some(
            root.join("brain")
                .join(id)
                .join(".system_generated/logs/transcript_full.jsonl")
                .as_path()
        )
    );
    assert_eq!(
        session.updated_at,
        Some(
            "2026-10-03 16:43:44.002530482+00:00"
                .parse::<DateTime<Utc>>()
                .expect("timestamp")
        )
    );

    let page = adapter.page(session, 0, 20).expect("page");
    assert_eq!(page.messages.len(), 4);
    assert!(page.messages.iter().any(|message| {
        message.role == MessageRole::User
            && message.content_parts.contains(&ContentPart::Text {
                text: "Build the importer".to_string(),
            })
    }));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Text {
            text: "Listing files again.".to_string(),
        })
    }));
    assert!(!page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Text {
            text: "Listing files.".to_string(),
        })
    }));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Reasoning {
            text: "Plan the work".to_string(),
        })
    }));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.iter().any(|part| match part {
            ContentPart::ToolCall { call } => call.name == "run_command",
            _ => false,
        })
    }));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.iter().any(|part| match part {
            ContentPart::ToolResult { result } => result.output == "file.txt",
            _ => false,
        })
    }));
    assert!(page.messages.iter().any(|message| message.role == MessageRole::System));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Text {
            text: "Checkpoint input_tokens=12 output_tokens=4".to_string(),
        })
    }));

    let first = adapter.page(session, 0, 1).expect("page 1");
    assert_eq!(first.messages.len(), 1);
    assert_eq!(first.next_offset, Some(1));
    let second = adapter.page(session, 1, 2).expect("page 2");
    assert_eq!(second.messages.len(), 2);
    assert_eq!(second.messages[0].ordinal, 1);
    assert_eq!(second.next_offset, Some(3));
    let last = adapter.page(session, 3, 2).expect("page 3");
    assert_eq!(last.messages.len(), 1);
    assert_eq!(last.next_offset, None);
}

#[test]
fn test_antigravity_transcript_reports_malformed_lines() {
    let home = TempDir::new().expect("tempdir");
    let root = ad_install(home.path(), "antigravity");
    let id = "malformed-transcript";
    write_summaries_database(
        &root.join("conversation_summaries.db"),
        &[SummaryRow {
            conversation_id: id.to_string(),
            title: "Broken lines".to_string(),
            ..Default::default()
        }],
    );
    write_transcript(
        &root,
        id,
        &[
            r#"{"step_index":0,"type":"USER_INPUT","content":"Hello"}"#,
            "not json at all",
            "[1,2,3]",
        ],
    );
    let environment = env(home.path());
    let adapter = AntigravityAdapter::new(environment.clone());
    let installation = adapter.discover(&environment, &PathOverrides::default());
    let outcome = adapter.scan(&environment, &installation, &[], None).expect("scan");
    let session = outcome.sessions.first().expect("session");
    let page = adapter.page(session, 0, 10).expect("page");
    assert_eq!(page.messages.len(), 1);
    assert_eq!(page.issues.len(), 2);
    assert!(page.issues.iter().all(|issue| issue.kind == "malformed-jsonl"));
    assert!(page.issues.iter().all(|issue| issue.byte_offset.is_some()));
    assert!(page.issues.iter().any(|issue| issue.detail == "Transcript line is not a JSON object."));
    assert!(page.issues.iter().any(|issue| issue.detail == "Transcript line could not be decoded."));
}

#[test]
fn test_antigravity_subagent_from_nesting_depth_and_agent_name() {
    let home = TempDir::new().expect("tempdir");
    let root = ad_install(home.path(), "antigravity");
    let parent = "11111111-1111-4111-8111-111111111111";
    let child = "22222222-2222-4222-8222-222222222222";
    write_summaries_database(
        &root.join("conversation_summaries.db"),
        &[
            SummaryRow {
                conversation_id: parent.to_string(),
                title: "Main".to_string(),
                preview: "Parent prompt".to_string(),
                workspace_uris: "[\"file:///tmp/app\"]".to_string(),
                step_count: 1,
                nesting_depth: 0,
                agent_name: String::new(),
                parent_conversation_id: Some(String::new()),
                ..Default::default()
            },
            SummaryRow {
                conversation_id: child.to_string(),
                title: "Helper".to_string(),
                preview: "Child prompt".to_string(),
                workspace_uris: "[\"file:///tmp/app\"]".to_string(),
                step_count: 1,
                nesting_depth: 1,
                agent_name: "researcher".to_string(),
                parent_conversation_id: Some(parent.to_string()),
                ..Default::default()
            },
        ],
    );
    write_transcript(
        &root,
        parent,
        &[r#"{"step_index":0,"type":"USER_INPUT","content":"Parent prompt"}"#],
    );
    write_transcript(
        &root,
        child,
        &[r#"{"step_index":0,"type":"USER_INPUT","content":"Child prompt"}"#],
    );

    let environment = env(home.path());
    let adapter = AntigravityAdapter::new(environment.clone());
    let installation = adapter.discover(&environment, &PathOverrides::default());
    let outcome = adapter.scan(&environment, &installation, &[], None).expect("scan");
    assert_eq!(outcome.sessions.len(), 2);
    let helper = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == child)
        .expect("helper");
    assert!(helper.is_subagent);
    assert_eq!(helper.subagent_type.as_deref(), Some("researcher"));
    assert_eq!(
        helper.parent_session_id.as_deref(),
        Some(format!("antigravity:{}", parent).as_str())
    );
    let main = outcome
        .sessions
        .iter()
        .find(|session| session.original_id == parent)
        .expect("main");
    assert!(!main.is_subagent);
    let project = outcome.projects.first().expect("project");
    assert_eq!(project.session_count, 1);
    assert_eq!(project.subagent_count, 1);
}

#[test]
fn test_antigravity_skips_side_questions_and_prefers_transcript_across_roots() {
    let home = TempDir::new().expect("tempdir");
    let cli = ad_install(home.path(), "antigravity-cli");
    let app = ad_install(home.path(), "antigravity");
    let shared = "33333333-3333-4333-8333-333333333333";
    let side = "44444444-4444-4444-8444-444444444444";
    let typed = "55555555-5555-4555-8555-555555555555";

    write_summaries_database(
        &cli.join("conversation_summaries.db"),
        &[SummaryRow {
            conversation_id: shared.to_string(),
            title: "CLI copy".to_string(),
            preview: "From database".to_string(),
            workspace_uris: "[\"file:///tmp/cli\"]".to_string(),
            step_count: 1,
            nesting_depth: 0,
            agent_name: String::new(),
            ..Default::default()
        }],
    );
    let cli_conversations = cli.join("conversations");
    std::fs::create_dir_all(&cli_conversations).expect("create cli conversations");
    write_steps_only_database(&cli_conversations.join(format!("{}.db", shared)), "From database", "Read");
    write_transcript(
        &cli,
        side,
        &[
            r#"{"step_index":0,"type":"USER_INPUT","content":"/btw what is this?"}"#,
            r#"{"step_index":1,"type":"PLANNER_RESPONSE","content":"A side answer."}"#,
        ],
    );
    write_typed_database(&cli_conversations.join(format!("{}.db", typed)), 22, "Hidden type");

    write_summaries_database(
        &app.join("conversation_summaries.db"),
        &[SummaryRow {
            conversation_id: shared.to_string(),
            title: "App copy".to_string(),
            preview: "From transcript".to_string(),
            workspace_uris: "[\"file:///tmp/app\"]".to_string(),
            step_count: 2,
            nesting_depth: 0,
            agent_name: String::new(),
            ..Default::default()
        }],
    );
    write_transcript(
        &app,
        shared,
        &[
            r#"{"step_index":0,"type":"USER_INPUT","content":"<USER_REQUEST>From transcript</USER_REQUEST>"}"#,
            r#"{"step_index":1,"type":"ERROR_MESSAGE","error":"model failed","content":""}"#,
        ],
    );

    let environment = env(home.path());
    let adapter = AntigravityAdapter::new(environment.clone());
    let installation = adapter.discover(&environment, &PathOverrides::default());
    assert_eq!(installation.store_path.as_deref().map(Path::new), Some(cli.as_path()));
    let outcome = adapter.scan(&environment, &installation, &[], None).expect("scan");
    let ids: BTreeSet<String> = outcome.sessions.iter().map(|session| session.original_id.clone()).collect();
    assert_eq!(ids, BTreeSet::from([shared.to_string()]));
    let session = outcome.sessions.first().expect("session");
    assert_eq!(session.title, "App copy");
    assert_eq!(session.project_path, "/tmp/app");
    assert!(session.source_path.as_deref().map(|path| path.ends_with("transcript_full.jsonl")).unwrap_or(false));

    let page = adapter.page(session, 0, 10).expect("page");
    assert!(page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Text {
            text: "From transcript".to_string(),
        })
    }));
    assert!(page.messages.iter().any(|message| {
        message.content_parts.contains(&ContentPart::Text {
            text: "model failed".to_string(),
        })
    }));
}

#[test]
fn test_antigravity_writer_status_ready_when_parent_exists_and_backup_kind() {
    let home = TempDir::new().expect("tempdir");
    let parent = ad_install(home.path(), "antigravity");
    let conversations = parent.join("conversations");
    let destination = AntigravityDestination::new();
    let status = destination.writer_status(&conversations).expect("status");
    assert!(status.is_ready);
    assert_eq!(status.writer_version, "antigravity-1");
    match destination.backup_kind(&conversations) {
        BackupKind::Files { root, index_files } => {
            assert_eq!(root, conversations);
            assert!(index_files.is_empty());
        }
        BackupKind::Sqlite(_) => panic!("Antigravity backups are file-based"),
    }

    let file_destination = home.path().join("not-a-dir");
    std::fs::write(&file_destination, b"x").expect("write file");
    let not_ready = destination.writer_status(&file_destination).expect("status file");
    assert!(!not_ready.is_ready);

    let missing = home.path().join("missing-root/conversations");
    let missing_status = destination.writer_status(&missing).expect("status missing");
    assert!(!missing_status.is_ready);
}

#[test]
fn test_antigravity_page_missing_source_and_fingerprint_none() {
    let adapter = AntigravityAdapter::new(HostEnvironment::isolated("/tmp/nonexistent-home"));
    let mut session = SessionSummary::new(
        AgentKind::Antigravity,
        "id".to_string(),
        ProjectSummary::project_id("/"),
        "/".to_string(),
        "Title".to_string(),
    );
    let page = adapter.page(&session, 0, 10).expect("page");
    assert!(page.messages.is_empty());
    assert_eq!(page.issues.len(), 1);
    assert_eq!(page.issues[0].kind, "missing-source");
    assert_eq!(page.issues[0].detail, "The session is not linked to a conversation source.");
    assert!(adapter.fingerprint(&session).expect("fingerprint").is_none());
    session.source_path = Some("/tmp/definitely-missing-session-source".to_string());
    let page = adapter.page(&session, 0, 10).expect("page missing");
    assert_eq!(page.issues.len(), 1);
    assert_eq!(page.issues[0].kind, "missing-source");
    assert!(page.issues[0].detail.contains("Conversation source no longer exists"));
    assert!(adapter.fingerprint(&session).is_err());
}
