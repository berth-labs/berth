use super::store::OpenCodeSchemaProfile;
use super::util::{
    identifier, last_path_component, legacy_origin_identifier, millis, normalize_conversation, origin_id_from_composite,
    origin_metadata, prefixed_id, sha1_hex, deterministic_seed, slug, role_raw,
};
use crate::agents::{CoreError, CoreResult};
use crate::migration::{PreparedWrite, WriteReceipt, WriterInput};
use crate::models::*;
use rusqlite::{params, Connection};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::Duration;

pub const LEGACY_WRITER_VERSION: &str = "native-1";
pub const LEGACY_VERSION_TAG: &str = "claude-code-migrated";
pub const V2_VERSION_TAG: &str = "berth-migrated";

#[derive(Debug, Clone)]
pub struct LegacyInput {
    pub session: SessionSummary,
    pub messages: Vec<Message>,
    pub parent_open_code_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct LegacyRows {
    pub projects: Vec<LegacyProjectRow>,
    pub sessions: Vec<LegacySessionRow>,
    pub messages: Vec<LegacyMessageRow>,
    pub parts: Vec<LegacyPartRow>,
    pub counts: LegacyCounts,
    pub skipped: BTreeMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct LegacyProjectRow {
    pub id: String,
    pub worktree: String,
    pub name: String,
    pub time_created: i64,
    pub time_updated: i64,
}

#[derive(Debug, Clone)]
pub struct LegacySessionRow {
    pub id: String,
    pub project_id: String,
    pub parent_id: Option<String>,
    pub slug: String,
    pub directory: String,
    pub title: String,
    pub version: String,
    pub metadata: String,
    pub time_created: i64,
    pub time_updated: i64,
}

#[derive(Debug, Clone)]
pub struct LegacyMessageRow {
    pub id: String,
    pub session_id: String,
    pub time_created: i64,
    pub data: String,
}

#[derive(Debug, Clone)]
pub struct LegacyPartRow {
    pub id: String,
    pub message_id: String,
    pub session_id: String,
    pub time_created: i64,
    pub data: String,
}

#[derive(Debug, Clone)]
struct ToolOutcome {
    output: String,
    is_error: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct TokenUsage {
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
}

#[derive(Debug, Clone)]
struct BuiltMessage {
    id: String,
    role: MessageRole,
    created: i64,
    record_id: String,
    parent_id: Option<String>,
    model: Option<String>,
    tokens: Option<TokenUsage>,
    parts: Vec<PartDraft>,
}

#[derive(Debug, Clone)]
enum PartDraft {
    Text { id: String, text: String },
    Reasoning { id: String, text: String },
    Tool { id: String, call_id: String, name: String, input: Value, outcome: Option<ToolOutcome> },
    StepStart { id: String },
    StepFinish { id: String, tokens: Option<TokenUsage>, time: i64 },
}

impl PartDraft {
    fn id(&self) -> &str {
        match self {
            PartDraft::Text { id, .. }
            | PartDraft::Reasoning { id, .. }
            | PartDraft::Tool { id, .. }
            | PartDraft::StepStart { id }
            | PartDraft::StepFinish { id, .. } => id,
        }
    }

    fn with_id(self, new_id: String) -> PartDraft {
        match self {
            PartDraft::Text { text, .. } => PartDraft::Text { id: new_id, text },
            PartDraft::Reasoning { text, .. } => PartDraft::Reasoning { id: new_id, text },
            PartDraft::Tool { call_id, name, input, outcome, .. } => {
                PartDraft::Tool { id: new_id, call_id, name, input, outcome }
            }
            PartDraft::StepStart { .. } => PartDraft::StepStart { id: new_id },
            PartDraft::StepFinish { tokens, time, .. } => PartDraft::StepFinish { id: new_id, tokens, time },
        }
    }

    fn data(&self, time: i64) -> String {
        let object = match self {
            PartDraft::Text { text, .. } => json!({ "type": "text", "text": text }),
            PartDraft::Reasoning { text, .. } => json!({ "type": "reasoning", "text": text }),
            PartDraft::Tool { call_id, name, input, outcome, .. } => {
                let status = outcome
                    .as_ref()
                    .map(|outcome| if outcome.is_error { "error" } else { "completed" })
                    .unwrap_or("completed");
                let output = outcome.as_ref().map(|outcome| outcome.output.as_str()).unwrap_or("");
                json!({
                    "type": "tool",
                    "tool": name,
                    "callID": call_id,
                    "state": {
                        "status": status,
                        "input": input,
                        "output": output,
                        "title": name,
                        "time": { "compacted": false }
                    }
                })
            }
            PartDraft::StepStart { .. } => json!({
                "type": "step-start",
                "snapshot": "",
                "time": { "created": time, "completed": time }
            }),
            PartDraft::StepFinish { tokens, .. } => {
                let usage = tokens.unwrap_or_default();
                json!({
                    "type": "step-finish",
                    "reason": "stop",
                    "snapshot": "",
                    "cost": 0,
                    "files": {},
                    "hash": {},
                    "metadata": {},
                    "time": { "created": time, "completed": time },
                    "tokens": {
                        "total": usage.input + usage.output,
                        "input": usage.input,
                        "output": usage.output,
                        "reasoning": 0,
                        "cache": { "read": usage.cache_read, "write": usage.cache_write }
                    }
                })
            }
        };
        serde_json::to_string(&object).unwrap_or_default()
    }
}

struct MappingState {
    skipped: BTreeMap<String, usize>,
    tool_calls: usize,
}

impl MappingState {
    fn new() -> Self {
        Self { skipped: BTreeMap::new(), tool_calls: 0 }
    }

    fn skip(&mut self, reason: &str) {
        *self.skipped.entry(reason.to_string()).or_insert(0) += 1;
    }
}

pub fn identifier_for_session(origin: &str) -> String {
    identifier("ses", &format!("session:{origin}"))
}

pub fn project_identifier(worktree: &str) -> String {
    sha1_hex(worktree)
}

pub fn legacy_rows(inputs: &[LegacyInput], existing_project_ids: &BTreeSet<String>) -> LegacyRows {
    let mut rows = LegacyRows::default();
    let mut known_projects: BTreeSet<String> = existing_project_ids.clone();
    for input in inputs {
        let session = &input.session;
        let origin = &session.original_id;
        let open_code_id = identifier_for_session(origin);
        let project_id = project_identifier(&session.project_path);
        let created = millis(session.created_at);
        let updated = millis(session.updated_at).max(created);

        if !known_projects.contains(&project_id) {
            known_projects.insert(project_id.clone());
            rows.projects.push(LegacyProjectRow {
                id: project_id.clone(),
                worktree: session.project_path.clone(),
                name: last_path_component(&session.project_path),
                time_created: created,
                time_updated: updated,
            });
        }

        let mut metadata = Map::new();
        metadata.insert("claude_code_origin".into(), Value::String(origin.clone()));
        metadata.insert("is_subagent".into(), Value::Bool(session.is_subagent));
        if let Some(parent) = &session.parent_session_id {
            metadata.insert(
                "claude_code_parent".into(),
                Value::String(legacy_origin_identifier(parent)),
            );
        }
        let metadata_text = serde_json::to_string(&Value::Object(metadata)).unwrap_or_default();
        rows.sessions.push(LegacySessionRow {
            id: open_code_id.clone(),
            project_id: project_id.clone(),
            parent_id: input.parent_open_code_id.clone(),
            slug: slug(session),
            directory: session.project_path.clone(),
            title: session.title.clone(),
            version: LEGACY_VERSION_TAG.to_string(),
            metadata: metadata_text,
            time_created: created,
            time_updated: updated,
        });

        let mut stats = MappingState::new();
        let mut built: Vec<BuiltMessage> = Vec::new();
        let mut last_user_id: Option<String> = None;
        let mut pending_results: HashMap<String, ToolOutcome> = HashMap::new();

        for (ordinal, message) in input.messages.iter().enumerate() {
            let message_time = if millis(message.timestamp) == 0 { created } else { millis(message.timestamp) };
            let record_id = record_identity(message, &format!("{origin}:{ordinal}"));
            match message.role {
                MessageRole::User => {
                    let mut texts: Vec<String> = Vec::new();
                    for part in &message.content_parts {
                        match part {
                            ContentPart::Text { text } => texts.push(text.clone()),
                            ContentPart::ToolResult { result } => {
                                if let Some(call_id) = &result.call_id {
                                    pending_results.insert(
                                        call_id.clone(),
                                        ToolOutcome { output: result.output.clone(), is_error: result.is_error },
                                    );
                                }
                            }
                            ContentPart::FileReference { .. } => stats.skip("file reference"),
                            ContentPart::ToolCall { .. } | ContentPart::Reasoning { .. } => {
                                stats.skip("unexpected part in user record")
                            }
                            ContentPart::Unknown { kind, .. } => stats.skip(kind),
                        }
                    }
                    if texts.is_empty() {
                        continue;
                    }
                    let id = identifier("msg", &format!("message:{origin}:{ordinal}"));
                    let parts = texts
                        .iter()
                        .enumerate()
                        .map(|(index, text)| PartDraft::Text {
                            id: identifier("prt", &format!("part:{origin}:{ordinal}:{index}")),
                            text: text.clone(),
                        })
                        .collect();
                    built.push(BuiltMessage {
                        id: id.clone(),
                        role: MessageRole::User,
                        created: message_time,
                        record_id,
                        parent_id: None,
                        model: None,
                        tokens: None,
                        parts,
                    });
                    last_user_id = Some(id);
                }
                MessageRole::Assistant => {
                    let id = identifier("msg", &format!("message:{origin}:{ordinal}"));
                    let mut parts: Vec<PartDraft> = Vec::new();
                    for part in &message.content_parts {
                        match part {
                            ContentPart::Text { text } => {
                                parts.push(PartDraft::Text { id: String::new(), text: text.clone() });
                            }
                            ContentPart::Reasoning { text } => {
                                parts.push(PartDraft::Reasoning { id: String::new(), text: text.clone() });
                            }
                            ContentPart::ToolCall { call } => {
                                let call_id = call
                                    .id
                                    .clone()
                                    .unwrap_or_else(|| format!("call-{ordinal}-{}", parts.len()));
                                parts.push(PartDraft::Tool {
                                    id: String::new(),
                                    call_id,
                                    name: call.name.clone(),
                                    input: call.input.clone(),
                                    outcome: None,
                                });
                            }
                            ContentPart::ToolResult { result } => {
                                if let Some(call_id) = &result.call_id {
                                    pending_results.insert(
                                        call_id.clone(),
                                        ToolOutcome { output: result.output.clone(), is_error: result.is_error },
                                    );
                                }
                            }
                            ContentPart::FileReference { .. } => stats.skip("file reference"),
                            ContentPart::Unknown { kind, .. } => stats.skip(kind),
                        }
                    }
                    let parts = parts
                        .into_iter()
                        .enumerate()
                        .map(|(index, draft)| {
                            draft.with_id(identifier("prt", &format!("part:{origin}:{ordinal}:{index}")))
                        })
                        .collect();
                    built.push(BuiltMessage {
                        id,
                        role: MessageRole::Assistant,
                        created: message_time,
                        record_id,
                        parent_id: last_user_id.clone(),
                        model: message.model.clone(),
                        tokens: token_usage(message),
                        parts,
                    });
                }
                MessageRole::System | MessageRole::Tool | MessageRole::Unknown => {
                    stats.skip(&format!("{} message", role_raw(message.role)));
                }
            }
        }

        for message in &mut built {
            for part in &mut message.parts {
                if let PartDraft::Tool { id, call_id, name, input, outcome } = part {
                    if outcome.is_none() {
                        let new_id = id.clone();
                        let new_call_id = call_id.clone();
                        let new_name = name.clone();
                        let new_input = input.clone();
                        let result = pending_results
                            .get(&new_call_id)
                            .cloned()
                            .unwrap_or(ToolOutcome { output: String::new(), is_error: false });
                        *part = PartDraft::Tool {
                            id: new_id,
                            call_id: new_call_id,
                            name: new_name,
                            input: new_input,
                            outcome: Some(result),
                        };
                        stats.tool_calls += 1;
                    }
                }
            }
        }

        for message in &built {
            rows.messages.push(LegacyMessageRow {
                id: message.id.clone(),
                session_id: open_code_id.clone(),
                time_created: message.created,
                data: message_data(message),
            });
            let parts: Vec<PartDraft> = if message.role == MessageRole::Assistant {
                let mut all = Vec::with_capacity(message.parts.len() + 2);
                all.push(PartDraft::StepStart {
                    id: identifier("prt", &format!("step-start:{}", message.id)),
                });
                all.extend(message.parts.iter().cloned());
                all.push(PartDraft::StepFinish {
                    id: identifier("prt", &format!("step-finish:{}", message.id)),
                    tokens: message.tokens,
                    time: message.created,
                });
                all
            } else {
                message.parts.clone()
            };
            for part in parts {
                rows.parts.push(LegacyPartRow {
                    id: part.id().to_string(),
                    message_id: message.id.clone(),
                    session_id: open_code_id.clone(),
                    time_created: message.created,
                    data: part.data(message.created),
                });
            }
            rows.counts.messages += 1;
            if message.role == MessageRole::User {
                rows.counts.user_messages += 1;
            }
        }
        rows.counts.sessions += 1;
        rows.counts.tool_calls += stats.tool_calls;
        for (reason, count) in stats.skipped {
            *rows.skipped.entry(reason).or_insert(0) += count;
        }
    }
    rows.counts.projects = rows.projects.len();
    rows.counts.parts = rows.parts.len();
    rows
}

fn number_to_i64(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(number)) => number.as_i64().or_else(|| number.as_f64().map(|f| f as i64)).unwrap_or(0),
        _ => 0,
    }
}

fn record_identity(message: &Message, fallback: &str) -> String {
    if let Some(ids) = message.metadata.get("recordIds").and_then(Value::as_array) {
        if let Some(first) = ids.first().and_then(Value::as_str) {
            return first.to_string();
        }
    }
    fallback.to_string()
}

fn token_usage(message: &Message) -> Option<TokenUsage> {
    let usage = message.metadata.get("usage")?;
    Some(TokenUsage {
        input: number_to_i64(usage.get("input_tokens")),
        output: number_to_i64(usage.get("output_tokens")),
        cache_read: number_to_i64(usage.get("cache_read_input_tokens")),
        cache_write: number_to_i64(usage.get("cache_creation_input_tokens")),
    })
}

fn message_data(message: &BuiltMessage) -> String {
    let mut object = Map::new();
    object.insert("agent".into(), Value::String("build".into()));
    object.insert("ccOriginID".into(), Value::String(message.record_id.clone()));
    match message.role {
        MessageRole::User => {
            object.insert("role".into(), Value::String("user".into()));
            object.insert(
                "model".into(),
                json!({ "modelID": "", "providerID": "", "variant": "thinking" }),
            );
            object.insert("summary".into(), json!({ "diffs": [] }));
            object.insert("time".into(), json!({ "created": message.created }));
        }
        _ => {
            let model = message.model.clone().unwrap_or_default();
            let provider = if model.starts_with("claude") { "anthropic" } else { "" };
            object.insert("role".into(), Value::String("assistant".into()));
            object.insert("mode".into(), Value::String("build".into()));
            object.insert("cost".into(), json!(0));
            object.insert("modelID".into(), Value::String(model));
            object.insert("providerID".into(), Value::String(provider.into()));
            object.insert("path".into(), json!({ "cwd": "", "root": "/" }));
            object.insert("serviceTier".into(), Value::String("standard".into()));
            object.insert("speed".into(), Value::String("standard".into()));
            object.insert("variant".into(), Value::String("thinking".into()));
            object.insert("time".into(), json!({ "created": message.created }));
            let tokens = message.tokens.unwrap_or_default();
            object.insert(
                "tokens".into(),
                json!({
                    "input": tokens.input,
                    "output": tokens.output,
                    "reasoning": 0,
                    "cache": { "read": tokens.cache_read, "write": tokens.cache_write }
                }),
            );
            if let Some(parent) = &message.parent_id {
                object.insert("parentID".into(), Value::String(parent.clone()));
            }
        }
    }
    serde_json::to_string(&Value::Object(object)).unwrap_or_default()
}

pub fn legacy_apply(rows: &LegacyRows, destination: &Path) -> CoreResult<WriteReceipt> {
    let mut conn = Connection::open(destination)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let tx = conn.transaction()?;
    for project in &rows.projects {
        tx.execute(
            "INSERT INTO project (id, worktree, name, time_created, time_updated, sandboxes)
             VALUES (?1, ?2, ?3, ?4, ?5, '[]')",
            params![project.id, project.worktree, project.name, project.time_created, project.time_updated],
        )?;
    }
    for session in &rows.sessions {
        tx.execute(
            "INSERT INTO session (id, project_id, parent_id, slug, directory, path, title, version, metadata, agent, time_created, time_updated)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, 'build', ?9, ?10)",
            params![
                session.id,
                session.project_id,
                session.parent_id,
                session.slug,
                session.directory,
                session.title,
                session.version,
                session.metadata,
                session.time_created,
                session.time_updated
            ],
        )?;
    }
    for message in &rows.messages {
        tx.execute(
            "INSERT INTO message (id, session_id, time_created, time_updated, data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![message.id, message.session_id, message.time_created, message.time_created, message.data],
        )?;
    }
    for part in &rows.parts {
        tx.execute(
            "INSERT INTO part (id, message_id, session_id, time_created, time_updated, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                part.id,
                part.message_id,
                part.session_id,
                part.time_created,
                part.time_created,
                part.data
            ],
        )?;
    }
    tx.commit()?;
    Ok(WriteReceipt::default())
}

pub fn legacy_writer_status(profile: &OpenCodeSchemaProfile) -> WriterStatus {
    let required_tables = ["project", "session", "message", "part"];
    let missing_tables: Vec<&str> = required_tables
        .iter()
        .copied()
        .filter(|table| !profile.has(table))
        .collect();
    if !missing_tables.is_empty() {
        return WriterStatus {
            is_ready: false,
            detail: format!("Missing tables: {}.", missing_tables.join(", ")),
            writer_version: LEGACY_WRITER_VERSION.to_string(),
        };
    }
    let required_columns: [(&str, &[&str]); 4] = [
        ("project", &["id", "worktree", "name", "time_created", "time_updated", "sandboxes"]),
        (
            "session",
            &[
                "id",
                "project_id",
                "parent_id",
                "slug",
                "directory",
                "path",
                "title",
                "version",
                "metadata",
                "agent",
                "time_created",
                "time_updated",
            ],
        ),
        ("message", &["id", "session_id", "time_created", "time_updated", "data"]),
        (
            "part",
            &["id", "message_id", "session_id", "time_created", "time_updated", "data"],
        ),
    ];
    let mut missing_columns: Vec<String> = Vec::new();
    for (table, columns) in required_columns {
        for column in columns {
            if !profile.has_column(column, table) {
                missing_columns.push(format!("{table}.{column}"));
            }
        }
    }
    if missing_columns.is_empty() {
        WriterStatus {
            is_ready: true,
            detail: format!("Legacy tables present ({}).", profile.summary()),
            writer_version: LEGACY_WRITER_VERSION.to_string(),
        }
    } else {
        WriterStatus {
            is_ready: false,
            detail: format!("Missing columns: {}.", missing_columns.join(", ")),
            writer_version: LEGACY_WRITER_VERSION.to_string(),
        }
    }
}

// MARK: - v2 writer

#[derive(Default)]
struct V2Payload {
    projects: Vec<V2Project>,
    sessions: Vec<V2Session>,
    messages: Vec<V2Message>,
    parts: Vec<V2Part>,
}

struct V2Project {
    id: String,
    worktree: String,
    name: String,
    time_created: i64,
    time_updated: i64,
}

struct V2Session {
    id: String,
    project_id: String,
    parent_id: Option<String>,
    slug: String,
    directory: String,
    title: String,
    version: String,
    metadata: String,
    model: Option<String>,
    time_created: i64,
    time_updated: i64,
}

struct V2Message {
    id: String,
    session_id: String,
    message_type: String,
    seq: i64,
    time: i64,
    data: String,
}

struct V2Part {
    message_id: String,
    session_id: String,
    ordinal: i64,
    part_type: String,
    call_id: Option<String>,
    time: i64,
    data: String,
}

pub fn target_session_id(source: AgentKind, origin_id: &str) -> String {
    if source == AgentKind::ClaudeCode {
        identifier("ses", &format!("session:{origin_id}"))
    } else {
        prefixed_id("ses", &deterministic_seed(source, origin_id, "session"), 26)
    }
}

pub fn v2_prepare(inputs: &[WriterInput], existing_project_ids: &BTreeSet<String>) -> PreparedWrite {
    let mut payload = V2Payload::default();
    let mut known_projects: BTreeSet<String> = existing_project_ids.clone();
    let mut counts = LegacyCounts::default();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();

    for input in inputs {
        let session = &input.session;
        let origin = &session.original_id;
        let target_id = target_session_id(session.agent, origin);
        ids.insert(origin.clone(), target_id.clone());
        let project_id = sha1_hex(&session.project_path);
        let created = millis(session.created_at);
        let updated = millis(session.updated_at).max(created);
        let conversation = normalize_conversation(&input.messages);

        if !known_projects.contains(&project_id) {
            known_projects.insert(project_id.clone());
            payload.projects.push(V2Project {
                id: project_id.clone(),
                worktree: session.project_path.clone(),
                name: last_path_component(&session.project_path),
                time_created: created,
                time_updated: updated,
            });
        }

        let parent_origin = session.parent_session_id.as_deref().map(origin_id_from_composite);
        let metadata = origin_metadata(
            session.agent,
            origin,
            parent_origin.as_deref(),
            session.is_subagent,
        );
        payload.sessions.push(V2Session {
            id: target_id.clone(),
            project_id: project_id.clone(),
            parent_id: input.parent_target_id.clone(),
            slug: slug(session),
            directory: session.project_path.clone(),
            title: session.title.clone(),
            version: V2_VERSION_TAG.to_string(),
            metadata: serde_json::to_string(&metadata).unwrap_or_default(),
            model: session.model.clone(),
            time_created: created,
            time_updated: updated,
        });

        let mut seq: i64 = 0;
        for turn in &conversation.turns {
            let time = if millis(turn.timestamp) == 0 { created } else { millis(turn.timestamp) };
            let message_id = prefixed_id(
                "msg",
                &deterministic_seed(session.agent, origin, &format!("message:{}", turn.source_ordinal)),
                26,
            );
            match turn.role {
                MessageRole::User => {
                    let text = turn.texts.join("\n");
                    payload.messages.push(V2Message {
                        id: message_id.clone(),
                        session_id: target_id.clone(),
                        message_type: "user".into(),
                        seq,
                        time,
                        data: serde_json::to_string(&json!({
                            "time": { "created": time },
                            "text": text,
                            "files": [],
                            "agents": []
                        }))
                        .unwrap_or_default(),
                    });
                    payload.parts.push(V2Part {
                        message_id: message_id.clone(),
                        session_id: target_id.clone(),
                        ordinal: 0,
                        part_type: "text".into(),
                        call_id: None,
                        time,
                        data: serde_json::to_string(&json!({ "type": "text", "text": text })).unwrap_or_default(),
                    });
                    counts.user_messages += 1;
                }
                MessageRole::Assistant => {
                    let mut content: Vec<Value> = Vec::new();
                    let mut ordinal: i64 = 0;
                    for reasoning in &turn.reasoning {
                        let part_value = json!({ "type": "reasoning", "text": reasoning });
                        content.push(part_value.clone());
                        payload.parts.push(V2Part {
                            message_id: message_id.clone(),
                            session_id: target_id.clone(),
                            ordinal,
                            part_type: "reasoning".into(),
                            call_id: None,
                            time,
                            data: serde_json::to_string(&part_value).unwrap_or_default(),
                        });
                        ordinal += 1;
                    }
                    for text in &turn.texts {
                        let part_value = json!({ "type": "text", "text": text });
                        content.push(part_value.clone());
                        payload.parts.push(V2Part {
                            message_id: message_id.clone(),
                            session_id: target_id.clone(),
                            ordinal,
                            part_type: "text".into(),
                            call_id: None,
                            time,
                            data: serde_json::to_string(&part_value).unwrap_or_default(),
                        });
                        ordinal += 1;
                    }
                    for tool in &turn.tools {
                        let state = json!({
                            "status": if tool.is_error { "error" } else { "completed" },
                            "input": tool.input,
                            "output": tool.output,
                            "title": tool.name,
                            "time": { "start": time, "end": time }
                        });
                        content.push(json!({
                            "type": "tool",
                            "id": tool.call_id,
                            "name": tool.name,
                            "executed": true,
                            "state": state
                        }));
                        payload.parts.push(V2Part {
                            message_id: message_id.clone(),
                            session_id: target_id.clone(),
                            ordinal,
                            part_type: "tool".into(),
                            call_id: Some(tool.call_id.clone()),
                            time,
                            data: serde_json::to_string(&json!({
                                "type": "tool",
                                "id": tool.call_id,
                                "name": tool.name,
                                "state": state
                            }))
                            .unwrap_or_default(),
                        });
                        ordinal += 1;
                        counts.tool_calls += 1;
                    }
                    let model_id = turn.model.clone().or_else(|| session.model.clone()).unwrap_or_default();
                    payload.messages.push(V2Message {
                        id: message_id.clone(),
                        session_id: target_id.clone(),
                        message_type: "assistant".into(),
                        seq,
                        time,
                        data: serde_json::to_string(&json!({
                            "time": { "created": time, "completed": time },
                            "agent": "build",
                            "model": { "id": model_id, "providerID": "" },
                            "content": content,
                            "finish": if turn.tools.is_empty() { "stop" } else { "tool-calls" },
                            "cost": 0,
                            "tokens": {
                                "input": 0,
                                "output": 0,
                                "reasoning": 0,
                                "cache": { "read": 0, "write": 0 }
                            }
                        }))
                        .unwrap_or_default(),
                    });
                }
                _ => {}
            }
            seq += 1;
            counts.messages += 1;
        }
        counts.sessions += 1;
        for (reason, count) in &conversation.skipped {
            *skipped.entry(reason.clone()).or_insert(0) += *count;
        }
    }
    counts.projects = payload.projects.len();
    counts.parts = payload.parts.len();
    PreparedWrite {
        counts,
        skipped,
        target_id_by_origin: ids,
        payload: Box::new(payload),
    }
}

fn table_columns(conn: &Connection, table: &str) -> CoreResult<BTreeSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let rows = stmt.query_map(params![], |row| row.get::<_, String>(1))?;
    let mut names = BTreeSet::new();
    for row in rows {
        names.insert(row?);
    }
    Ok(names)
}

pub fn v2_apply(prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
    let Some(payload) = prepared.payload.downcast_ref::<V2Payload>() else {
        return Err(CoreError::msg("The OpenCode v2 payload was missing."));
    };
    let mut conn = Connection::open(destination)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    let tx = conn.transaction()?;

    let project_columns = table_columns(&tx, "project")?;
    for project in &payload.projects {
        if project_columns.contains("time_active") {
            tx.execute(
                "INSERT INTO project (id, worktree, name, time_created, time_updated, time_active, sandboxes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]')",
                params![
                    project.id,
                    project.worktree,
                    project.name,
                    project.time_created,
                    project.time_updated,
                    project.time_updated
                ],
            )?;
        } else {
            tx.execute(
                "INSERT INTO project (id, worktree, name, time_created, time_updated, sandboxes)
                 VALUES (?1, ?2, ?3, ?4, ?5, '[]')",
                params![project.id, project.worktree, project.name, project.time_created, project.time_updated],
            )?;
        }
    }

    let session_columns = table_columns(&tx, "session_v2")?;
    for session in &payload.sessions {
        if session_columns.contains("cost") {
            tx.execute(
                "INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, path, title, version, metadata, agent, model,
                    cost, tokens_input, tokens_output, tokens_reasoning, tokens_cache_read, tokens_cache_write,
                    time_created, time_updated, resume_attempts, doorbell)
                 VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7, ?8, 'build', ?9, 0, 0, 0, 0, 0, 0, ?10, ?11, 0, 0)",
                params![
                    session.id,
                    session.project_id,
                    session.parent_id,
                    session.slug,
                    session.directory,
                    session.title,
                    session.version,
                    session.metadata,
                    session.model,
                    session.time_created,
                    session.time_updated
                ],
            )?;
        } else {
            tx.execute(
                "INSERT INTO session_v2 (id, project_id, parent_id, slug, directory, title, version, metadata, model, agent, time_created, time_updated)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'build', ?10, ?11)",
                params![
                    session.id,
                    session.project_id,
                    session.parent_id,
                    session.slug,
                    session.directory,
                    session.title,
                    session.version,
                    session.metadata,
                    session.model,
                    session.time_created,
                    session.time_updated
                ],
            )?;
        }
    }
    for message in &payload.messages {
        tx.execute(
            "INSERT INTO session_message (id, session_id, type, seq, time_created, time_updated, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                message.id,
                message.session_id,
                message.message_type,
                message.seq,
                message.time,
                message.time,
                message.data
            ],
        )?;
    }
    for part in &payload.parts {
        tx.execute(
            "INSERT INTO session_part (message_id, session_id, ordinal, type, call_id, time_created, time_updated, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                part.message_id,
                part.session_id,
                part.ordinal,
                part.part_type,
                part.call_id,
                part.time,
                part.time,
                part.data
            ],
        )?;
    }
    tx.commit()?;
    Ok(WriteReceipt::default())
}

pub fn legacy_prepare(inputs: &[WriterInput], existing_project_ids: &BTreeSet<String>) -> PreparedWrite {
    let legacy_inputs: Vec<LegacyInput> = inputs
        .iter()
        .map(|input| LegacyInput {
            session: input.session.clone(),
            messages: input.messages.clone(),
            parent_open_code_id: input.parent_target_id.clone(),
        })
        .collect();
    let rows = legacy_rows(&legacy_inputs, existing_project_ids);
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for input in inputs {
        ids.insert(input.session.original_id.clone(), identifier_for_session(&input.session.original_id));
    }
    PreparedWrite {
        counts: rows.counts.clone(),
        skipped: rows.skipped.clone(),
        target_id_by_origin: ids,
        payload: Box::new(rows),
    }
}

pub fn legacy_apply_prepared(prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
    let Some(rows) = prepared.payload.downcast_ref::<LegacyRows>() else {
        return Err(CoreError::msg("The OpenCode legacy payload was missing."));
    };
    legacy_apply(rows, destination)
}

/// Keeps a module-private field type used by `V2Payload` reachable for diagnostics.
#[allow(dead_code)]
fn _touch_payload_shapes(payload: &V2Payload) -> usize {
    payload.projects.len() + payload.sessions.len() + payload.messages.len() + payload.parts.len()
}
