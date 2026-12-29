use super::shared::{
    iso8601, json_compact, origin_id_from_composite_id, preview_line,
};
use super::{paths, CodexDestination, WRITER_VERSION};
use crate::agents::{CoreError, CoreResult};
use crate::migration::{
    DestinationAccess, DestinationWriter, PreparedWrite, WriteReceipt, WriterInput,
};
use crate::models::*;
use chrono::{DateTime, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct CodexWriter;

impl CodexWriter {
    pub fn new() -> Self {
        Self
    }
}

struct NormalizedTool {
    call_id: String,
    name: String,
    input: Value,
    output: String,
    is_error: bool,
}

struct NormalizedTurn {
    role: MessageRole,
    timestamp: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    model: Option<String>,
    texts: Vec<String>,
    reasoning: Vec<String>,
    tools: Vec<NormalizedTool>,
}

struct NormalizedConversation {
    turns: Vec<NormalizedTurn>,
    skipped: BTreeMap<String, usize>,
    user_prompt_count: usize,
    tool_call_count: usize,
}

fn object_input(input: Value) -> Value {
    match input {
        value @ Value::Object(_) => value,
        Value::String(text) => json!({ "input": text }),
        other => json!({ "input": other }),
    }
}

fn normalize_conversation(messages: &[Message]) -> NormalizedConversation {
    let mut turns: Vec<NormalizedTurn> = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending: HashMap<String, (String, bool)> = HashMap::new();
    let mut user_prompts = 0usize;
    let mut tools_count = 0usize;

    let skip = |skipped: &mut BTreeMap<String, usize>, reason: &str| {
        *skipped.entry(reason.to_string()).or_insert(0) += 1;
    };

    for (ordinal, message) in messages.iter().enumerate() {
        match message.role {
            MessageRole::User => {
                let mut texts: Vec<String> = Vec::new();
                for part in &message.content_parts {
                    match part {
                        ContentPart::Text { text } => {
                            if !text.is_empty() {
                                texts.push(text.clone());
                            }
                        }
                        ContentPart::ToolResult { result } => {
                            if let Some(call_id) = &result.call_id {
                                pending.insert(
                                    call_id.clone(),
                                    (result.output.clone(), result.is_error),
                                );
                            }
                        }
                        ContentPart::FileReference { .. } => skip(&mut skipped, "file reference"),
                        ContentPart::ToolCall { .. } | ContentPart::Reasoning { .. } => {
                            skip(&mut skipped, "unexpected part in user record")
                        }
                        ContentPart::Unknown { kind, .. } => skip(&mut skipped, kind),
                    }
                }
                if texts.is_empty() {
                    continue;
                }
                user_prompts += 1;
                turns.push(NormalizedTurn {
                    role: MessageRole::User,
                    timestamp: message.timestamp,
                    model: message.model.clone(),
                    texts,
                    reasoning: Vec::new(),
                    tools: Vec::new(),
                });
            }
            MessageRole::Assistant => {
                let mut texts: Vec<String> = Vec::new();
                let mut reasoning: Vec<String> = Vec::new();
                let mut calls: Vec<NormalizedTool> = Vec::new();
                for part in &message.content_parts {
                    match part {
                        ContentPart::Text { text } => {
                            if !text.is_empty() {
                                texts.push(text.clone());
                            }
                        }
                        ContentPart::Reasoning { text } => {
                            if !text.is_empty() {
                                reasoning.push(text.clone());
                            }
                        }
                        ContentPart::ToolCall { call } => {
                            let id = call
                                .id
                                .clone()
                                .unwrap_or_else(|| format!("call-{}-{}", ordinal, calls.len()));
                            calls.push(NormalizedTool {
                                call_id: id,
                                name: call.name.clone(),
                                input: object_input(call.input.clone()),
                                output: String::new(),
                                is_error: false,
                            });
                        }
                        ContentPart::ToolResult { result } => {
                            if let Some(call_id) = &result.call_id {
                                pending.insert(
                                    call_id.clone(),
                                    (result.output.clone(), result.is_error),
                                );
                            }
                        }
                        ContentPart::FileReference { .. } => skip(&mut skipped, "file reference"),
                        ContentPart::Unknown { kind, .. } => skip(&mut skipped, kind),
                    }
                }
                turns.push(NormalizedTurn {
                    role: MessageRole::Assistant,
                    timestamp: message.timestamp,
                    model: message.model.clone(),
                    texts,
                    reasoning,
                    tools: calls,
                });
            }
            MessageRole::System => skip(&mut skipped, "system message"),
            MessageRole::Tool => skip(&mut skipped, "tool message"),
            MessageRole::Unknown => skip(&mut skipped, "unknown message"),
        }
    }

    for turn in turns.iter_mut() {
        for tool in turn.tools.iter_mut() {
            if let Some((output, is_error)) = pending.get(&tool.call_id) {
                tool.output = output.clone();
                tool.is_error = *is_error;
            }
            tools_count += 1;
        }
    }

    NormalizedConversation {
        turns,
        skipped,
        user_prompt_count: user_prompts,
        tool_call_count: tools_count,
    }
}

fn response_item(time: &str, payload: Value) -> String {
    json_compact(&json!({
        "timestamp": time,
        "type": "response_item",
        "payload": payload,
    }))
}

fn rollout_lines(
    session: &SessionSummary,
    conversation: &NormalizedConversation,
    target_id: &str,
    parent_origin: Option<&str>,
    now: DateTime<Utc>,
) -> Vec<String> {
    let created = session.created_at.unwrap_or(now);
    let stamp = iso8601(&created);
    let mut origin_fields = serde_json::Map::new();
    origin_fields.insert("agent".to_string(), Value::String(session.agent.raw().to_string()));
    origin_fields.insert("id".to_string(), Value::String(session.original_id.clone()));
    if let Some(parent_origin) = parent_origin {
        origin_fields.insert("parent".to_string(), Value::String(parent_origin.to_string()));
    }
    let mut payload = serde_json::Map::new();
    payload.insert("id".to_string(), Value::String(target_id.to_string()));
    payload.insert("timestamp".to_string(), Value::String(stamp.clone()));
    payload.insert("cwd".to_string(), Value::String(session.project_path.clone()));
    payload.insert("originator".to_string(), Value::String("berth".to_string()));
    payload.insert("cli_version".to_string(), Value::String("berth".to_string()));
    payload.insert("source".to_string(), Value::String("cli".to_string()));
    payload.insert(
        "model_provider".to_string(),
        Value::String(session.model.clone().unwrap_or_default()),
    );
    payload.insert("berth_origin".to_string(), Value::Object(origin_fields));
    let meta = json!({
        "timestamp": stamp,
        "type": "session_meta",
        "payload": Value::Object(payload),
    });
    let mut lines = vec![json_compact(&meta)];

    for turn in &conversation.turns {
        let time = iso8601(&turn.timestamp.unwrap_or(created));
        match turn.role {
            MessageRole::User => {
                let text = turn.texts.join("\n");
                lines.push(response_item(
                    &time,
                    json!({
                        "type": "message",
                        "role": "user",
                        "content": [{"type": "input_text", "text": text}],
                    }),
                ));
            }
            MessageRole::Assistant => {
                for reasoning in &turn.reasoning {
                    lines.push(response_item(
                        &time,
                        json!({
                            "type": "reasoning",
                            "summary": [{"type": "summary_text", "text": reasoning}],
                        }),
                    ));
                }
                if !turn.texts.is_empty() {
                    let text = turn.texts.join("\n");
                    lines.push(response_item(
                        &time,
                        json!({
                            "type": "message",
                            "role": "assistant",
                            "content": [{"type": "output_text", "text": text}],
                        }),
                    ));
                }
                for tool in &turn.tools {
                    lines.push(response_item(
                        &time,
                        json!({
                            "type": "function_call",
                            "name": tool.name,
                            "arguments": json_compact(&tool.input),
                            "call_id": tool.call_id,
                        }),
                    ));
                    lines.push(response_item(
                        &time,
                        json!({
                            "type": "function_call_output",
                            "call_id": tool.call_id,
                            "output": tool.output,
                        }),
                    ));
                }
            }
            _ => {}
        }
    }
    lines
}

struct CodexPayload {
    sessions: Vec<CodexPreparedSession>,
}

#[allow(dead_code)]
struct CodexPreparedSession {
    target_id: String,
    origin_id: String,
    origin_agent: AgentKind,
    parent_origin_id: Option<String>,
    title: String,
    cwd: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    model: Option<String>,
    first_user_message: String,
    user_prompt_count: usize,
    lines: Vec<String>,
}

impl DestinationWriter for CodexWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn writer_version(&self) -> String {
        WRITER_VERSION.to_string()
    }

    fn prepare(
        &self,
        inputs: &[WriterInput],
        _destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let access = CodexDestination::new();
        let mut payload = CodexPayload { sessions: Vec::new() };
        let mut counts = LegacyCounts::default();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut known_projects = existing_project_ids.clone();
        let now = Utc::now();

        for input in inputs {
            let session = &input.session;
            let origin = session.original_id.clone();
            let target_id = access.target_session_id(session.agent, &origin);
            ids.insert(origin.clone(), target_id.clone());
            let conversation = normalize_conversation(&input.messages);
            for (reason, count) in &conversation.skipped {
                *skipped.entry(reason.clone()).or_insert(0) += *count;
            }
            let project_id = super::shared::project_id(&session.project_path);
            if !known_projects.contains(&project_id) {
                known_projects.insert(project_id);
                counts.projects += 1;
            }
            let parent_origin = session
                .parent_session_id
                .as_deref()
                .map(origin_id_from_composite_id);
            let created_at = session.created_at.unwrap_or(now);
            let updated_at = session.updated_at.unwrap_or(session.created_at.unwrap_or(now));
            let lines = rollout_lines(
                session,
                &conversation,
                &target_id,
                parent_origin.as_deref(),
                now,
            );
            let first_user_message = conversation
                .turns
                .iter()
                .find(|turn| turn.role == MessageRole::User)
                .map(|turn| turn.texts.join("\n"))
                .unwrap_or_default();
            let lines_len = lines.len();
            payload.sessions.push(CodexPreparedSession {
                target_id,
                origin_id: origin,
                origin_agent: session.agent,
                parent_origin_id: parent_origin,
                title: session.title.clone(),
                cwd: session.project_path.clone(),
                created_at,
                updated_at,
                model: session.model.clone(),
                first_user_message,
                user_prompt_count: conversation.user_prompt_count,
                lines,
            });
            counts.sessions += 1;
            counts.user_messages += conversation.user_prompt_count;
            counts.tool_calls += conversation.tool_call_count;
            counts.messages += conversation.turns.len();
            counts.parts += lines_len;
        }

        Ok(PreparedWrite {
            counts,
            skipped,
            target_id_by_origin: ids,
            payload: Box::new(payload),
        })
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let Some(payload) = prepared.payload.downcast_ref::<CodexPayload>() else {
            return Err(CoreError::msg("The Codex payload was missing."));
        };
        std::fs::create_dir_all(destination)?;
        let snapshots = IndexSnapshot::capture(destination)?;
        let mut created: Vec<PathBuf> = Vec::new();
        let outcome: CoreResult<WriteReceipt> = (|| {
            let existing_ids = CodexDestination::new().session_ids(destination)?;
            for session in &payload.sessions {
                if existing_ids.contains(&session.target_id) {
                    return Err(CoreError::msg(format!(
                        "Session {} already exists in the Codex home.",
                        session.target_id
                    )));
                }
                let written_at = Utc::now();
                let directory = super::shared::day_directory(destination, &written_at);
                std::fs::create_dir_all(&directory)?;
                let url =
                    unique_rollout_url(&directory, &session.target_id, &written_at)?;
                let body = format!("{}\n", session.lines.join("\n"));
                write_new_file(&url, body.as_bytes())?;
                created.push(url.clone());
                append_index(session, destination, &written_at, &mut created)?;
                insert_thread(session, &url, destination, &written_at, &mut created)?;
            }
            Ok(WriteReceipt {
                created_paths: created
                    .iter()
                    .map(|path| path.to_string_lossy().to_string())
                    .collect(),
            })
        })();
        match outcome {
            Ok(receipt) => Ok(receipt),
            Err(error) => {
                rollback(&created, &snapshots);
                Err(error)
            }
        }
    }
}

fn write_new_file(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

fn unique_rollout_url(
    directory: &Path,
    session_id: &str,
    date: &DateTime<Utc>,
) -> CoreResult<PathBuf> {
    let mut candidate_date = *date;
    for _ in 0..120 {
        let name = super::shared::rollout_file_name(session_id, &candidate_date);
        let path = directory.join(name);
        if !super::shared::std_file_exists(&path) {
            return Ok(path);
        }
        candidate_date += chrono::Duration::seconds(1);
    }
    Err(CoreError::msg(format!(
        "Could not allocate a new rollout file for {}.",
        session_id
    )))
}

fn append_index(
    session: &CodexPreparedSession,
    home: &Path,
    date: &DateTime<Utc>,
    created: &mut Vec<PathBuf>,
) -> CoreResult<()> {
    let url = paths::session_index(home);
    let existed = super::shared::std_file_exists(&url);
    let line = format!(
        "{}\n",
        json_compact(&json!({
            "id": session.target_id.as_str(),
            "thread_name": session.title.as_str(),
            "updated_at": iso8601(date),
        }))
    );
    if existed {
        let mut file = std::fs::OpenOptions::new().append(true).open(&url)?;
        file.write_all(line.as_bytes())?;
    } else {
        std::fs::write(&url, line.as_bytes())?;
        created.push(url);
    }
    Ok(())
}

const THREADS_TABLE_SQL: &str = r#"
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
    preview TEXT NOT NULL DEFAULT '',
    created_at_ms INTEGER,
    updated_at_ms INTEGER
)
"#;

fn insert_thread(
    session: &CodexPreparedSession,
    rollout: &Path,
    home: &Path,
    date: &DateTime<Utc>,
    created: &mut Vec<PathBuf>,
) -> CoreResult<()> {
    let existing = paths::newest_state_database(home);
    let created_database = existing.is_none();
    let database_url = existing.unwrap_or_else(|| paths::default_state_database(home));
    let mut connection = Connection::open(&database_url)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    {
        let transaction = connection.transaction()?;
        let mut tables = Vec::new();
        {
            let mut statement =
                transaction.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            for name in rows {
                tables.push(name?);
            }
        }
        if !tables.iter().any(|name| name == "threads") {
            transaction.execute_batch(THREADS_TABLE_SQL)?;
        }
        let mut columns: BTreeSet<String> = BTreeSet::new();
        {
            let mut statement = transaction.prepare("PRAGMA table_info(threads)")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
            for name in rows {
                columns.insert(name?);
            }
        }
        insert_thread_row(&transaction, &columns, session, rollout, date)?;
        transaction.commit()?;
    }
    if created_database {
        created.push(database_url);
    }
    Ok(())
}

fn insert_thread_row(
    connection: &Connection,
    columns: &BTreeSet<String>,
    session: &CodexPreparedSession,
    rollout: &Path,
    date: &DateTime<Utc>,
) -> CoreResult<()> {
    let seconds = date.timestamp();
    let millis = ((date.timestamp() as f64
        + date.timestamp_subsec_nanos() as f64 / 1_000_000_000.0)
        * 1000.0)
        .round() as i64;
    let mut pairs: Vec<(&'static str, SqlValue)> = Vec::new();
    {
        let mut add = |column: &'static str, value: SqlValue| {
            if columns.contains(column) {
                pairs.push((column, value));
            }
        };
        add("id", SqlValue::Text(session.target_id.clone()));
        add(
            "rollout_path",
            SqlValue::Text(rollout.to_string_lossy().to_string()),
        );
        add("created_at", SqlValue::Integer(seconds));
        add("updated_at", SqlValue::Integer(seconds));
        add("source", SqlValue::Text("cli".to_string()));
        add(
            "model_provider",
            SqlValue::Text(session.model.clone().unwrap_or_default()),
        );
        add("cwd", SqlValue::Text(session.cwd.clone()));
        add("title", SqlValue::Text(session.title.clone()));
        add("sandbox_policy", SqlValue::Text("{}".to_string()));
        add("approval_mode", SqlValue::Text("on-request".to_string()));
        add("tokens_used", SqlValue::Integer(0));
        add(
            "has_user_event",
            SqlValue::Integer(if session.user_prompt_count > 0 { 1 } else { 0 }),
        );
        add("archived", SqlValue::Integer(0));
        add("cli_version", SqlValue::Text("berth".to_string()));
        add(
            "first_user_message",
            SqlValue::Text(session.first_user_message.clone()),
        );
        add(
            "preview",
            SqlValue::Text(preview_line(&session.first_user_message, 120)),
        );
        add("created_at_ms", SqlValue::Integer(millis));
        add("updated_at_ms", SqlValue::Integer(millis));
        add("memory_mode", SqlValue::Text("enabled".to_string()));
        add(
            "model",
            match &session.model {
                Some(model) => SqlValue::Text(model.clone()),
                None => SqlValue::Null,
            },
        );
        add("recency_at", SqlValue::Integer(seconds));
        add("recency_at_ms", SqlValue::Integer(millis));
        add("history_mode", SqlValue::Text("legacy".to_string()));
    }
    if !pairs.iter().any(|(name, _)| *name == "id") {
        return Err(CoreError::msg("The threads table has no id column."));
    }
    let names: Vec<&str> = pairs.iter().map(|(name, _)| *name).collect();
    let placeholders = vec!["?"; names.len()].join(", ");
    let sql = format!(
        "INSERT INTO threads ({}) VALUES ({})",
        names.join(", "),
        placeholders
    );
    let values: Vec<SqlValue> = pairs.into_iter().map(|(_, value)| value).collect();
    connection.execute(&sql, rusqlite::params_from_iter(values.iter()))?;
    Ok(())
}

struct IndexSnapshot {
    path: PathBuf,
    existed: bool,
    data: Option<Vec<u8>>,
    wal: Option<Vec<u8>>,
    shm: Option<Vec<u8>>,
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

impl IndexSnapshot {
    fn capture(home: &Path) -> CoreResult<Vec<Self>> {
        let mut urls = vec![paths::session_index(home)];
        if let Some(state) = paths::newest_state_database(home) {
            urls.push(state);
        } else {
            urls.push(paths::default_state_database(home));
        }
        let mut snapshots = Vec::new();
        for path in urls {
            let existed = super::shared::std_file_exists(&path);
            let data = if existed { Some(std::fs::read(&path)?) } else { None };
            let wal_path = sidecar(&path, "-wal");
            let shm_path = sidecar(&path, "-shm");
            let wal = if existed { std::fs::read(wal_path).ok() } else { None };
            let shm = if existed { std::fs::read(shm_path).ok() } else { None };
            snapshots.push(IndexSnapshot { path, existed, data, wal, shm });
        }
        Ok(snapshots)
    }

    fn restore(&self) {
        let wal_path = sidecar(&self.path, "-wal");
        let shm_path = sidecar(&self.path, "-shm");
        if self.existed {
            if let Some(data) = &self.data {
                let _ = std::fs::remove_file(&wal_path);
                let _ = std::fs::remove_file(&shm_path);
                let _ = std::fs::write(&self.path, data);
                if let Some(wal) = &self.wal {
                    let _ = std::fs::write(&wal_path, wal);
                } else {
                    let _ = std::fs::remove_file(&wal_path);
                }
                if let Some(shm) = &self.shm {
                    let _ = std::fs::write(&shm_path, shm);
                } else {
                    let _ = std::fs::remove_file(&shm_path);
                }
            }
        } else if super::shared::std_file_exists(&self.path) {
            let _ = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(&wal_path);
            let _ = std::fs::remove_file(&shm_path);
        }
    }
}

fn rollback(created: &[PathBuf], snapshots: &[IndexSnapshot]) {
    for url in created.iter().rev() {
        let _ = std::fs::remove_file(url);
        if url.extension().and_then(|extension| extension.to_str()) == Some("sqlite") {
            let _ = std::fs::remove_file(sidecar(url, "-wal"));
            let _ = std::fs::remove_file(sidecar(url, "-shm"));
        }
    }
    for snapshot in snapshots {
        snapshot.restore();
    }
}
