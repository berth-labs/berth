use super::common::{
    compact_text, date_from_epoch, epoch_millis, epoch_seconds, json_number_i64,
    normalize_conversation, object_input, parse_origin_json, preview_line, truncated,
};
use super::protobuf_wire::{Field, ProtobufWire};
use super::summaries::{table_columns, table_exists};
use super::transcript;
use crate::agents::CoreResult;
use crate::db::open_read_only;
use crate::models::*;
use chrono::{DateTime, Utc};
use rusqlite::types::Value as DbValue;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(crate) const STEP_TYPE_TOOL_OUTPUT: i64 = 7;
pub(crate) const STEP_TYPE_TOOL_ACTION: i64 = 9;
pub(crate) const STEP_TYPE_USER_MESSAGE: i64 = 14;
pub(crate) const STEP_TYPE_MODEL_PROSE: i64 = 15;
pub(crate) const STEP_TYPE_TERMINAL: i64 = 21;

#[derive(Debug, Clone)]
pub(crate) struct AntigravityStep {
    pub(crate) idx: i64,
    pub(crate) step_type: Option<i64>,
    #[allow(dead_code)]
    pub(crate) status: Option<i64>,
    pub(crate) metadata: Option<Vec<u8>>,
    pub(crate) payload: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AntigravitySnapshot {
    pub(crate) original_id: String,
    pub(crate) title: String,
    pub(crate) workspace: String,
    pub(crate) created_at: Option<DateTime<Utc>>,
    pub(crate) updated_at: Option<DateTime<Utc>>,
    pub(crate) origin_json: Option<String>,
    pub(crate) message_count: usize,
    pub(crate) tool_call_count: usize,
    pub(crate) user_prompt_count: usize,
    pub(crate) search_text: String,
    pub(crate) has_meta: bool,
    #[serde(default)]
    pub(crate) parent_conversation_id: Option<String>,
    #[serde(default)]
    pub(crate) is_subagent: bool,
    #[serde(default)]
    pub(crate) agent_name: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
}

impl AntigravitySnapshot {
    pub(crate) fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }

    pub(crate) fn decode(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedStep {
    pub(crate) idx: i64,
    pub(crate) step_type: i64,
    pub(crate) status: i64,
    pub(crate) metadata: Option<Vec<u8>>,
    pub(crate) payload: Vec<u8>,
}

#[derive(Debug, Clone)]
pub(crate) struct PreparedSession {
    pub(crate) target_id: String,
    pub(crate) title: String,
    pub(crate) workspace: String,
    pub(crate) created_at: Option<DateTime<Utc>>,
    pub(crate) updated_at: Option<DateTime<Utc>>,
    pub(crate) origin_json: String,
    pub(crate) steps: Vec<PreparedStep>,
}

#[derive(Debug, Default)]
pub(crate) struct AntigravityPayload {
    pub(crate) sessions: Vec<PreparedSession>,
}

pub(crate) struct AntigravityStore;

impl AntigravityStore {
    pub(crate) fn read_snapshot(url: &Path) -> CoreResult<AntigravitySnapshot> {
        let original_id = url
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let conn = open_read_only(url)?;
        let has_meta = table_exists(&conn, "trajectory_meta")?;
        let mut title = String::new();
        let mut workspace = "/".to_string();
        let mut created_at: Option<DateTime<Utc>> = None;
        let mut updated_at: Option<DateTime<Utc>> = None;
        let mut origin_json: Option<String> = None;
        if has_meta {
            let columns: BTreeSet<String> = table_columns(&conn, "trajectory_meta")?.into_iter().collect();
            if columns.contains("title") || columns.contains("workspace") || columns.contains("origin_json") {
                let title_sql = if columns.contains("title") { "title" } else { "NULL AS title" };
                let workspace_sql = if columns.contains("workspace") { "workspace" } else { "NULL AS workspace" };
                let created_sql = if columns.contains("time_created") {
                    "time_created"
                } else {
                    "NULL AS time_created"
                };
                let updated_sql = if columns.contains("time_updated") {
                    "time_updated"
                } else {
                    "NULL AS time_updated"
                };
                let origin_sql = if columns.contains("origin_json") {
                    "origin_json"
                } else {
                    "NULL AS origin_json"
                };
                let sql = format!(
                    "SELECT {}, {}, {}, {}, {} FROM trajectory_meta LIMIT 1",
                    title_sql, workspace_sql, created_sql, updated_sql, origin_sql
                );
                let row = conn
                    .query_row(&sql, [], |row| {
                        let mut values = Vec::with_capacity(5);
                        for index in 0..5 {
                            values.push(row.get::<_, DbValue>(index)?);
                        }
                        Ok(values)
                    })
                    .optional()?;
                if let Some(values) = row {
                    if let Some(text) = db_string(&values[0]) {
                        title = text;
                    }
                    if let Some(recorded) = db_string(&values[1]) {
                        if !recorded.is_empty() {
                            workspace = recorded.replace("file://", "");
                        }
                    }
                    created_at = date_from_epoch(epoch_value(&values[2]));
                    updated_at = date_from_epoch(epoch_value(&values[3]));
                    if let DbValue::Text(text) = &values[4] {
                        origin_json = Some(text.clone());
                    }
                }
            }
        }

        let steps = load_steps(&conn)?;
        let mapped = AntigravityCodec::messages(
            &steps,
            &SessionSummary::composite_id(AgentKind::Antigravity, &original_id),
        );
        let first_user = mapped
            .iter()
            .find(|message| message.role == MessageRole::User)
            .and_then(|message| {
                message.content_parts.iter().find_map(|part| match part {
                    ContentPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
            });
        if title.is_empty() {
            title = match first_user {
                Some(text) => preview_line(&text, 120),
                None => original_id.clone(),
            };
        }
        if created_at.is_none() {
            created_at = mapped.first().and_then(|message| message.timestamp);
        }
        if updated_at.is_none() {
            updated_at = mapped.last().and_then(|message| message.timestamp).or(created_at);
        }
        let normalized = normalize_conversation(&mapped);
        let joined = normalized
            .turns
            .iter()
            .flat_map(|turn| turn.texts.iter().cloned())
            .collect::<Vec<String>>()
            .join("\n");
        let excerpt = truncated(&joined, 2_000);
        Ok(AntigravitySnapshot {
            original_id,
            title,
            workspace: if workspace.is_empty() { "/".to_string() } else { workspace },
            created_at,
            updated_at,
            origin_json,
            message_count: mapped.len(),
            tool_call_count: normalized.tool_call_count,
            user_prompt_count: normalized.user_prompt_count,
            search_text: excerpt,
            has_meta,
            parent_conversation_id: None,
            is_subagent: false,
            agent_name: None,
            model: None,
        })
    }

    pub(crate) fn trajectory_type(url: &Path) -> Option<i64> {
        if !url.exists() {
            return None;
        }
        let conn = open_read_only(url).ok()?;
        if !table_exists(&conn, "trajectory_meta").ok()? {
            return None;
        }
        let columns: BTreeSet<String> = table_columns(&conn, "trajectory_meta").ok()?.into_iter().collect();
        if !columns.contains("trajectory_type") {
            return None;
        }
        let value = conn
            .query_row("SELECT trajectory_type FROM trajectory_meta LIMIT 1", [], |row| {
                row.get::<_, DbValue>(0)
            })
            .optional()
            .ok()??;
        db_opt_int(&value)
    }

    pub(crate) fn is_side_question(url: &Path) -> bool {
        let original_id = url
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut session = SessionSummary::new(
            AgentKind::Antigravity,
            original_id,
            "probe".to_string(),
            "/".to_string(),
            String::new(),
        );
        session.source_path = Some(url.to_string_lossy().to_string());
        let Ok(messages) = Self::messages(&session) else { return false };
        let first_user = messages
            .iter()
            .find(|message| message.role == MessageRole::User)
            .and_then(|message| {
                message.content_parts.iter().find_map(|part| match part {
                    ContentPart::Text { text } => Some(text.clone()),
                    _ => None,
                })
            });
        transcript::looks_like_side_question(first_user.as_deref())
    }

    pub(crate) fn messages(session: &SessionSummary) -> CoreResult<Vec<Message>> {
        let Some(path) = session.source_path.as_deref() else { return Ok(Vec::new()) };
        let conn = open_read_only(Path::new(path))?;
        let steps = load_steps(&conn)?;
        Ok(AntigravityCodec::messages(&steps, &session.id))
    }

    pub(crate) fn quick_check(url: &Path) -> CoreResult<String> {
        let conn = open_read_only(url)?;
        let result = conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, Option<String>>(0))
            .optional()?;
        Ok(result.flatten().unwrap_or_else(|| "unknown".to_string()))
    }

    pub(crate) fn write_new_database(session: &PreparedSession, url: &Path) -> CoreResult<()> {
        let result = (|| -> CoreResult<()> {
            let mut conn = rusqlite::Connection::open(url)?;
            let tx = conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE steps (
                    idx INTEGER PRIMARY KEY,
                    step_type INTEGER,
                    status INTEGER,
                    metadata BLOB,
                    step_payload BLOB
                );
                CREATE TABLE trajectory_meta (
                    trajectory_id TEXT,
                    title TEXT,
                    workspace TEXT,
                    time_created INTEGER,
                    time_updated INTEGER,
                    origin_json TEXT
                );",
            )?;
            {
                let mut statement = tx.prepare(
                    "INSERT INTO steps (idx, step_type, status, metadata, step_payload) VALUES (?, ?, ?, ?, ?)",
                )?;
                for step in &session.steps {
                    statement.execute(rusqlite::params![
                        step.idx,
                        step.step_type,
                        step.status,
                        step.metadata.as_deref(),
                        step.payload.as_slice(),
                    ])?;
                }
            }
            tx.execute(
                "INSERT INTO trajectory_meta (trajectory_id, title, workspace, time_created, time_updated, origin_json) VALUES (?, ?, ?, ?, ?, ?)",
                rusqlite::params![
                    &session.target_id,
                    &session.title,
                    &session.workspace,
                    epoch_millis(session.created_at.as_ref()),
                    epoch_millis(session.updated_at.as_ref().or(session.created_at.as_ref())),
                    &session.origin_json,
                ],
            )?;
            tx.commit()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(url);
        }
        result
    }
}

fn load_steps(conn: &rusqlite::Connection) -> CoreResult<Vec<AntigravityStep>> {
    if !table_exists(conn, "steps")? {
        return Ok(Vec::new());
    }
    let columns: BTreeSet<String> = table_columns(conn, "steps")?.into_iter().collect();
    let idx = if columns.contains("idx") { "idx" } else { "rowid" };
    let type_column = if columns.contains("step_type") { "step_type" } else { "NULL" };
    let status_column = if columns.contains("status") { "status" } else { "NULL" };
    let metadata_column = if columns.contains("metadata") { "metadata" } else { "NULL" };
    let payload_column = if columns.contains("step_payload") { "step_payload" } else { "NULL" };
    let sql = format!(
        "SELECT {} AS idx, {} AS step_type, {} AS status, {} AS metadata, {} AS step_payload FROM steps ORDER BY {} ASC",
        idx, type_column, status_column, metadata_column, payload_column, idx
    );
    let mut statement = conn.prepare(&sql)?;
    let mapped = statement.query_map([], |row| {
        let mut values = Vec::with_capacity(5);
        for index in 0..5 {
            values.push(row.get::<_, DbValue>(index)?);
        }
        Ok(values)
    })?;
    let mut steps = Vec::new();
    for row in mapped {
        let values = row?;
        steps.push(AntigravityStep {
            idx: db_opt_int(&values[0]).unwrap_or(0),
            step_type: db_opt_int(&values[1]),
            status: db_opt_int(&values[2]),
            metadata: db_blob(&values[3]),
            payload: db_blob(&values[4]).unwrap_or_default(),
        });
    }
    Ok(steps)
}

fn db_string(value: &DbValue) -> Option<String> {
    match value {
        DbValue::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn epoch_value(value: &DbValue) -> Option<i64> {
    match value {
        DbValue::Integer(number) => Some(*number),
        DbValue::Real(number) => Some(*number as i64),
        DbValue::Text(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn db_opt_int(value: &DbValue) -> Option<i64> {
    match value {
        DbValue::Integer(number) => Some(*number),
        DbValue::Real(number) => Some(*number as i64),
        DbValue::Text(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn db_blob(value: &DbValue) -> Option<Vec<u8>> {
    match value {
        DbValue::Blob(bytes) => Some(bytes.clone()),
        DbValue::Text(text) => Some(text.as_bytes().to_vec()),
        _ => None,
    }
}

// MARK: - Codec

#[derive(Default)]
struct ToolMeta {
    call_id: Option<String>,
    name: Option<String>,
    arguments_json: Option<String>,
}

impl ToolMeta {
    fn merge(&mut self, json: &Value) {
        if self.call_id.is_none() {
            self.call_id = json
                .get("call_id")
                .and_then(Value::as_str)
                .or_else(|| json.get("callId").and_then(Value::as_str))
                .or_else(|| json.get("id").and_then(Value::as_str))
                .map(str::to_string);
        }
        if self.name.is_none() {
            self.name = json
                .get("tool_name")
                .and_then(Value::as_str)
                .or_else(|| json.get("toolName").and_then(Value::as_str))
                .or_else(|| json.get("name").and_then(Value::as_str))
                .map(str::to_string);
        }
        if self.arguments_json.is_none() {
            if let Some(text) = json
                .get("argumentsJson")
                .and_then(Value::as_str)
                .or_else(|| json.get("arguments_json").and_then(Value::as_str))
            {
                self.arguments_json = Some(text.to_string());
            } else if let Some(object) = json.get("arguments").or_else(|| json.get("input")) {
                self.arguments_json = Some(compact_text(object));
            }
        }
    }
}

pub(crate) struct AntigravityCodec;

impl AntigravityCodec {
    pub(crate) fn messages(from_steps: &[AntigravityStep], session_id: &str) -> Vec<Message> {
        let mut messages: Vec<Message> = Vec::new();
        for step in from_steps {
            let fields = ProtobufWire::decode(&step.payload);
            let step_type = step
                .step_type
                .unwrap_or_else(|| ProtobufWire::first_varint(&fields, 1).map(|v| v as i64).unwrap_or(0));
            let timestamp = timestamp_from_fields(&fields);
            let metadata = tool_metadata(step.metadata.as_deref(), &fields, &step.payload);
            let ordinal = messages.len();
            let mut message_metadata = BTreeMap::new();
            message_metadata.insert("stepType".to_string(), json_number_i64(step_type));
            message_metadata.insert("idx".to_string(), json_number_i64(step.idx));
            match step_type {
                STEP_TYPE_USER_MESSAGE => {
                    let text = user_text(&fields, &step.payload);
                    messages.push(Message {
                        id: format!("{}:{}", session_id, ordinal),
                        session_id: session_id.to_string(),
                        ordinal,
                        role: MessageRole::User,
                        timestamp,
                        model: None,
                        content_parts: if text.is_empty() {
                            Vec::new()
                        } else {
                            vec![ContentPart::Text { text }]
                        },
                        metadata: message_metadata,
                    });
                }
                STEP_TYPE_MODEL_PROSE => {
                    let text = prose_text(&fields, &step.payload);
                    messages.push(Message {
                        id: format!("{}:{}", session_id, ordinal),
                        session_id: session_id.to_string(),
                        ordinal,
                        role: MessageRole::Assistant,
                        timestamp,
                        model: None,
                        content_parts: if text.is_empty() {
                            Vec::new()
                        } else {
                            vec![ContentPart::Text { text }]
                        },
                        metadata: message_metadata,
                    });
                }
                STEP_TYPE_TOOL_ACTION | STEP_TYPE_TERMINAL => {
                    messages.push(Message {
                        id: format!("{}:{}", session_id, ordinal),
                        session_id: session_id.to_string(),
                        ordinal,
                        role: MessageRole::Assistant,
                        timestamp,
                        model: None,
                        content_parts: vec![ContentPart::ToolCall {
                            call: tool_call(step_type, &metadata, &step.payload),
                        }],
                        metadata: message_metadata,
                    });
                }
                STEP_TYPE_TOOL_OUTPUT => {
                    messages.push(Message {
                        id: format!("{}:{}", session_id, ordinal),
                        session_id: session_id.to_string(),
                        ordinal,
                        role: MessageRole::User,
                        timestamp,
                        model: None,
                        content_parts: vec![ContentPart::ToolResult {
                            result: tool_result(&metadata, &fields, &step.payload),
                        }],
                        metadata: message_metadata,
                    });
                }
                _ => continue,
            }
        }
        messages
    }

    pub(crate) fn steps(
        conversation: &super::common::NormalizedConversation,
        fallback_time: Option<&DateTime<Utc>>,
    ) -> Vec<PreparedStep> {
        let mut steps: Vec<PreparedStep> = Vec::new();
        for turn in &conversation.turns {
            let time = turn.timestamp.clone().or_else(|| fallback_time.cloned());
            if turn.role == MessageRole::User {
                push_step(
                    &mut steps,
                    STEP_TYPE_USER_MESSAGE,
                    encode_user(&turn.texts.join("\n"), time.as_ref()),
                    None,
                );
                continue;
            }
            for text in turn.reasoning.iter().chain(turn.texts.iter()) {
                push_step(
                    &mut steps,
                    STEP_TYPE_MODEL_PROSE,
                    encode_prose(text, time.as_ref()),
                    None,
                );
            }
            for tool in &turn.tools {
                let arguments = compact_text(&object_input(&tool.input));
                let step_type = if tool.name.to_lowercase() == "terminal" {
                    STEP_TYPE_TERMINAL
                } else {
                    STEP_TYPE_TOOL_ACTION
                };
                let metadata = tool_metadata_json(Some(&tool.call_id), Some(&tool.name), Some(&arguments));
                push_step(
                    &mut steps,
                    step_type,
                    encode_tool(
                        step_type,
                        &tool.name,
                        &arguments,
                        Some(&tool.call_id),
                        time.as_ref(),
                    ),
                    Some(metadata.into_bytes()),
                );
                let output_metadata = tool_metadata_json(Some(&tool.call_id), Some(&tool.name), None);
                push_step(
                    &mut steps,
                    STEP_TYPE_TOOL_OUTPUT,
                    encode_output(
                        &tool.output,
                        Some(&tool.call_id),
                        tool.is_error,
                        time.as_ref(),
                    ),
                    Some(output_metadata.into_bytes()),
                );
            }
        }
        steps
    }

    pub(crate) fn summary(
        snapshot: &AntigravitySnapshot,
        file: &Path,
        origin_to_id: &BTreeMap<String, String>,
        known_ids: &BTreeSet<String>,
    ) -> SessionSummary {
        let original_id = snapshot.original_id.clone();
        let parsed = parse_origin_json(snapshot.origin_json.as_deref());
        let mut parent_session_id: Option<String> = None;
        let mut is_subagent = snapshot.is_subagent;
        if let Some(parent) = &snapshot.parent_conversation_id {
            if !parent.is_empty() {
                is_subagent = true;
                parent_session_id = Some(SessionSummary::composite_id(AgentKind::Antigravity, parent));
            }
        }
        if let Some((_, _, Some(parent_origin))) = &parsed {
            if !parent_origin.is_empty() {
                is_subagent = true;
                let parent_original = if origin_to_id.contains_key(parent_origin) {
                    origin_to_id.get(parent_origin).cloned().unwrap_or_else(|| parent_origin.clone())
                } else if known_ids.contains(parent_origin) {
                    parent_origin.clone()
                } else {
                    parent_origin.clone()
                };
                parent_session_id = Some(SessionSummary::composite_id(
                    AgentKind::Antigravity,
                    &parent_original,
                ));
            }
        }
        let project_path = if snapshot.workspace.is_empty() {
            "/".to_string()
        } else {
            snapshot.workspace.clone()
        };
        let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
        metadata.insert(
            "sourceFile".to_string(),
            Value::String(file.to_string_lossy().to_string()),
        );
        metadata.insert(
            "userPromptCount".to_string(),
            json_number_i64(snapshot.user_prompt_count as i64),
        );
        metadata.insert("hasTrajectoryMeta".to_string(), Value::Bool(snapshot.has_meta));
        if let Some(origin_json) = &snapshot.origin_json {
            metadata.insert("originJSON".to_string(), Value::String(origin_json.clone()));
        }
        let source_path = file.to_string_lossy().to_string();
        let mut session = SessionSummary::new(
            AgentKind::Antigravity,
            original_id,
            ProjectSummary::project_id(&project_path),
            project_path,
            snapshot.title.clone(),
        );
        session.parent_session_id = parent_session_id;
        session.is_subagent = is_subagent;
        session.subagent_type = snapshot.agent_name.clone();
        session.created_at = snapshot.created_at;
        session.updated_at = snapshot.updated_at;
        session.message_count = snapshot.message_count;
        session.tool_call_count = snapshot.tool_call_count;
        session.model = snapshot.model.clone();
        session.source_path = Some(source_path);
        session.metadata = metadata;
        session.search_text = snapshot.search_text.clone();
        session
    }

    pub(crate) fn projects(from_sessions: &[SessionSummary]) -> Vec<ProjectSummary> {
        let mut projects_by_id: BTreeMap<String, ProjectSummary> = BTreeMap::new();
        for session in from_sessions {
            let project = projects_by_id.entry(session.project_id.clone()).or_insert_with(|| {
                let name = if session.project_path == "/" {
                    "/".to_string()
                } else {
                    Path::new(&session.project_path)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| session.project_path.clone())
                };
                ProjectSummary {
                    id: session.project_id.clone(),
                    agent: AgentKind::Antigravity,
                    path: session.project_path.clone(),
                    name,
                    session_count: 0,
                    subagent_count: 0,
                    last_activity_at: None,
                    path_is_inferred: false,
                    agents: vec![AgentKind::Antigravity],
                }
            });
            if session.is_subagent {
                project.subagent_count += 1;
            } else {
                project.session_count += 1;
            }
            if let Some(activity) = session.updated_at {
                let newer = project.last_activity_at.map(|current| activity > current).unwrap_or(true);
                if newer {
                    project.last_activity_at = Some(activity);
                }
            }
        }
        let mut projects: Vec<ProjectSummary> = projects_by_id.into_values().collect();
        projects.sort_by(|left, right| {
            right
                .last_activity_at
                .cmp(&left.last_activity_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        projects
    }
}

fn push_step(steps: &mut Vec<PreparedStep>, step_type: i64, payload: Vec<u8>, metadata: Option<Vec<u8>>) {
    let idx = steps.len() as i64;
    steps.push(PreparedStep { idx, step_type, status: 1, metadata, payload });
}

pub(crate) fn encode_user(text: &str, time: Option<&DateTime<Utc>>) -> Vec<u8> {
    let mut fields: Vec<Field> = vec![Field::varint(1, STEP_TYPE_USER_MESSAGE as u64)];
    if let Some(stamp) = timestamp_fields(time) {
        fields.push(Field::length_delimited(5, ProtobufWire::encode(&stamp)));
    }
    let nested = vec![Field::length_delimited(2, text.as_bytes().to_vec())];
    fields.push(Field::length_delimited(19, ProtobufWire::encode(&nested)));
    ProtobufWire::encode(&fields)
}

pub(crate) fn encode_prose(text: &str, time: Option<&DateTime<Utc>>) -> Vec<u8> {
    let mut fields: Vec<Field> = vec![
        Field::varint(1, STEP_TYPE_MODEL_PROSE as u64),
        Field::length_delimited(2, text.as_bytes().to_vec()),
    ];
    if let Some(stamp) = timestamp_fields(time) {
        fields.push(Field::length_delimited(5, ProtobufWire::encode(&stamp)));
    }
    ProtobufWire::encode(&fields)
}

fn encode_tool(
    step_type: i64,
    name: &str,
    arguments_json: &str,
    call_id: Option<&str>,
    time: Option<&DateTime<Utc>>,
) -> Vec<u8> {
    let mut fields: Vec<Field> = vec![
        Field::varint(1, step_type as u64),
        Field::length_delimited(2, name.as_bytes().to_vec()),
        Field::length_delimited(3, name.as_bytes().to_vec()),
        Field::length_delimited(6, arguments_json.as_bytes().to_vec()),
    ];
    if let Some(call_id) = call_id {
        fields.push(Field::length_delimited(4, call_id.as_bytes().to_vec()));
    }
    if let Some(stamp) = timestamp_fields(time) {
        fields.push(Field::length_delimited(5, ProtobufWire::encode(&stamp)));
    }
    ProtobufWire::encode(&fields)
}

fn encode_output(
    output: &str,
    call_id: Option<&str>,
    is_error: bool,
    time: Option<&DateTime<Utc>>,
) -> Vec<u8> {
    let mut fields: Vec<Field> = vec![
        Field::varint(1, STEP_TYPE_TOOL_OUTPUT as u64),
        Field::length_delimited(2, output.as_bytes().to_vec()),
        Field::varint(3, u64::from(is_error)),
    ];
    if let Some(call_id) = call_id {
        fields.push(Field::length_delimited(4, call_id.as_bytes().to_vec()));
    }
    if let Some(stamp) = timestamp_fields(time) {
        fields.push(Field::length_delimited(5, ProtobufWire::encode(&stamp)));
    }
    ProtobufWire::encode(&fields)
}

fn tool_metadata_json(call_id: Option<&str>, name: Option<&str>, arguments_json: Option<&str>) -> String {
    let mut object = Map::new();
    if let Some(call_id) = call_id {
        object.insert("call_id".to_string(), Value::String(call_id.to_string()));
    }
    if let Some(name) = name {
        object.insert("tool_name".to_string(), Value::String(name.to_string()));
    }
    if let Some(arguments_json) = arguments_json {
        object.insert("argumentsJson".to_string(), Value::String(arguments_json.to_string()));
    }
    compact_text(&Value::Object(object))
}

fn harvested_text(payload: &[u8]) -> String {
    ProtobufWire::harvest_strings(payload)
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

fn user_text(fields: &[Field], payload: &[u8]) -> String {
    let nested = ProtobufWire::nested(fields, 19);
    if let Some(text) = ProtobufWire::first_string(&nested, 2) {
        if !text.is_empty() {
            return text;
        }
    }
    if let Some(text) = ProtobufWire::first_string(&nested, 1) {
        if !text.is_empty() {
            return text;
        }
    }
    if let Some(text) = ProtobufWire::first_string(fields, 1) {
        if !text.is_empty() {
            return text;
        }
    }
    harvested_text(payload)
}

fn prose_text(fields: &[Field], payload: &[u8]) -> String {
    if let Some(text) = ProtobufWire::first_string(fields, 2) {
        if !text.is_empty() {
            return text;
        }
    }
    harvested_text(payload)
}

fn timestamp_from_parts(seconds: u64, nanos: u64) -> Option<DateTime<Utc>> {
    let seconds = i64::try_from(seconds).ok()?;
    let carry = i64::try_from(nanos / 1_000_000_000).ok()?;
    let total = seconds.checked_add(carry)?;
    let sub = (nanos % 1_000_000_000) as u32;
    DateTime::<Utc>::from_timestamp(total, sub)
}

fn timestamp_from_fields(fields: &[Field]) -> Option<DateTime<Utc>> {
    let nested = ProtobufWire::nested(fields, 5);
    if let Some(seconds) = ProtobufWire::first_varint(&nested, 1) {
        let nanos = ProtobufWire::first_varint(&nested, 2).unwrap_or(0);
        return timestamp_from_parts(seconds, nanos);
    }
    // Some payloads wrap the timestamp one level deeper.
    let inner = ProtobufWire::nested(&nested, 1);
    let seconds = ProtobufWire::first_varint(&inner, 1)?;
    let nanos = ProtobufWire::first_varint(&inner, 2).unwrap_or(0);
    timestamp_from_parts(seconds, nanos)
}

fn timestamp_fields(date: Option<&DateTime<Utc>>) -> Option<Vec<Field>> {
    let date = date?;
    let interval = epoch_seconds(date);
    let seconds_float = if interval > 0.0 { interval.trunc() } else { 0.0 };
    let seconds = seconds_float as u64;
    let nanos = ((interval - seconds as f64) * 1_000_000_000.0).max(0.0).round() as u64;
    Some(vec![Field::varint(1, seconds), Field::varint(2, nanos)])
}

fn tool_metadata(blob: Option<&[u8]>, payload_fields: &[Field], payload: &[u8]) -> ToolMeta {
    let mut meta = ToolMeta::default();
    if let Some(blob) = blob.filter(|data| !data.is_empty()) {
        if let Ok(json) = serde_json::from_slice::<Value>(blob) {
            meta.merge(&json);
        } else {
            let fields = ProtobufWire::decode(blob);
            if let Some(text) = ProtobufWire::first_string(&fields, 1) {
                if meta.call_id.is_none() {
                    meta.call_id = Some(text);
                }
            }
            if let Some(text) = ProtobufWire::first_string(&fields, 2) {
                if meta.name.is_none() {
                    meta.name = Some(text);
                }
            }
            if let Some(text) = ProtobufWire::first_string(&fields, 3) {
                if meta.arguments_json.is_none() {
                    meta.arguments_json = Some(text);
                }
            }
            for string in ProtobufWire::harvest_strings(blob) {
                if let Ok(json) = serde_json::from_str::<Value>(&string) {
                    meta.merge(&json);
                }
            }
        }
    }
    if meta.call_id.is_none() {
        meta.call_id = ProtobufWire::first_string(payload_fields, 4);
    }
    if meta.name.is_none() {
        meta.name = ProtobufWire::first_string(payload_fields, 3)
            .or_else(|| ProtobufWire::first_string(payload_fields, 2));
    }
    if meta.arguments_json.is_none() {
        meta.arguments_json = ProtobufWire::first_string(payload_fields, 6);
    }
    if meta.name.is_none() || meta.arguments_json.is_none() {
        for string in ProtobufWire::harvest_strings(payload) {
            if let Ok(json) = serde_json::from_str::<Value>(&string) {
                meta.merge(&json);
            }
        }
    }
    meta
}

fn tool_call(step_type: i64, metadata: &ToolMeta, payload: &[u8]) -> ToolCall {
    let mut name = metadata.name.clone();
    let mut arguments = metadata.arguments_json.clone();
    if name.is_none() || arguments.is_none() {
        let harvested = ProtobufWire::harvest_strings(payload);
        if arguments.is_none() {
            arguments = harvested
                .iter()
                .find(|text| text.starts_with('{') || text.starts_with('['))
                .cloned();
        }
        if name.is_none() {
            name = harvested
                .iter()
                .find(|text| !text.starts_with('{') && !text.starts_with('['))
                .cloned();
        }
    }
    if step_type == STEP_TYPE_TERMINAL && name.as_deref().map(|s| s.is_empty()).unwrap_or(true) {
        name = Some("terminal".to_string());
    }
    let resolved_name = match name {
        Some(value) if !value.is_empty() => value,
        _ => "tool".to_string(),
    };
    let input = if let Some(arguments) = &arguments {
        if let Ok(parsed) = serde_json::from_str::<Value>(arguments) {
            parsed
        } else if !arguments.is_empty() {
            let mut map = Map::new();
            map.insert("input".to_string(), Value::String(arguments.clone()));
            Value::Object(map)
        } else {
            Value::Object(Map::new())
        }
    } else {
        Value::Object(Map::new())
    };
    ToolCall {
        id: metadata.call_id.clone(),
        name: resolved_name,
        input,
        status: None,
    }
}

fn tool_result(metadata: &ToolMeta, fields: &[Field], payload: &[u8]) -> ToolResult {
    let output = ProtobufWire::first_string(fields, 2).unwrap_or_else(|| harvested_text(payload));
    let is_error = ProtobufWire::first_varint(fields, 3).unwrap_or(0) != 0;
    let call_id = metadata
        .call_id
        .clone()
        .or_else(|| ProtobufWire::first_string(fields, 4));
    ToolResult { call_id, output, is_error, raw: None }
}


