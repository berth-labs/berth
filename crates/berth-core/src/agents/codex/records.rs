use super::shared::*;
use crate::models::*;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

const INJECTED_PREFIXES: [&str; 4] = [
    "# AGENTS.md instructions",
    "<environment_context>",
    "<user_instructions>",
    "<turn_aborted>",
];
const IDE_CONTEXT_PREFIX: &str = "# Context from my IDE setup:";
const REQUEST_MARKER: &str = "my request for codex";

#[derive(Debug, Clone)]
pub struct SessionMeta {
    pub id: Option<String>,
    pub cwd: Option<String>,
    pub cli_version: Option<String>,
    pub model_provider: Option<String>,
    pub timestamp: Option<DateTime<Utc>>,
    pub origin: Option<Origin>,
    pub is_subagent: bool,
    pub parent_id: Option<String>,
}

pub fn session_meta(record: &Value) -> Option<SessionMeta> {
    if jstr(record, "type") != Some("session_meta") {
        return None;
    }
    let payload = jget(record, "payload").unwrap_or(record);
    let origin = jget(payload, "berth_origin").and_then(parse_origin_marker_value);
    let source = jget(payload, "source");
    let timestamp = timestamp_of_record(record)
        .or_else(|| jstr(payload, "timestamp").and_then(parse_timestamp));
    Some(SessionMeta {
        id: jstr(payload, "id").map(str::to_string),
        cwd: jstr(payload, "cwd").map(str::to_string),
        cli_version: jstr(payload, "cli_version").map(str::to_string),
        model_provider: jstr(payload, "model_provider").map(str::to_string),
        timestamp,
        origin,
        is_subagent: is_subagent_source(source),
        parent_id: subagent_parent_id(source),
    })
}

pub fn is_subagent_source(source: Option<&Value>) -> bool {
    let Some(source) = source else {
        return false;
    };
    if let Some(text) = source.as_str() {
        return text.to_lowercase().contains("subagent");
    }
    if let Some(object) = source.as_object() {
        if object.contains_key("subagent") {
            return true;
        }
        if object
            .keys()
            .any(|key| key.to_lowercase().contains("subagent"))
        {
            return true;
        }
    }
    json_compact(source).to_lowercase().contains("subagent")
}

pub fn subagent_parent_id(source: Option<&Value>) -> Option<String> {
    let source = source?;
    let subagent = jget(source, "subagent");
    if let Some(value) = subagent
        .and_then(|value| jget(value, "thread_spawn"))
        .and_then(|value| jget(value, "parent_thread_id"))
    {
        if let Some(text) = nonempty_value(Some(value)) {
            return Some(text);
        }
    }
    if let Some(value) = subagent.and_then(|value| jget(value, "parent_thread_id")) {
        if let Some(text) = nonempty_value(Some(value)) {
            return Some(text);
        }
    }
    if let Some(value) = jget(source, "parent_thread_id") {
        if let Some(text) = nonempty_value(Some(value)) {
            return Some(text);
        }
    }
    None
}

pub fn payload_call_id(payload: &Value) -> Option<String> {
    jstr(payload, "call_id")
        .or_else(|| jstr(payload, "id"))
        .map(str::to_string)
}

pub fn first_user_text(record: &Value) -> Option<String> {
    if jstr(record, "type") != Some("response_item") {
        return None;
    }
    let empty = Value::Object(Map::new());
    let payload = jget(record, "payload").unwrap_or(&empty);
    if jstr(payload, "type") != Some("message") || jstr(payload, "role") != Some("user") {
        return None;
    }
    let texts: Vec<String> = text_parts(jget(payload, "content"))
        .into_iter()
        .filter_map(|part| match part {
            ContentPart::Text { text } => visible_user_text(&text),
            _ => None,
        })
        .collect();
    let joined = texts.join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn visible_user_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if INJECTED_PREFIXES
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        return None;
    }
    if trimmed.starts_with(IDE_CONTEXT_PREFIX) {
        return extract_ide_request(trimmed);
    }
    Some(trimmed.to_string())
}

pub fn extract_ide_request(text: &str) -> Option<String> {
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut prompt: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        let Some(payload) = request_heading_payload(line) else {
            continue;
        };
        if !payload.is_empty() {
            prompt = Some(payload);
            continue;
        }
        let following = if index + 1 < lines.len() {
            lines[index + 1..].join("\n")
        } else {
            String::new()
        };
        let trimmed = following.trim();
        prompt = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
    }
    prompt
}

pub fn request_heading_payload(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if !trimmed.starts_with('#') {
        return None;
    }
    let heading = trimmed.trim_start_matches('#').trim();
    let lowered = heading.to_lowercase();
    if !lowered.starts_with(REQUEST_MARKER) {
        return None;
    }
    let marker_chars = REQUEST_MARKER.chars().count();
    let heading_chars: Vec<char> = heading.chars().collect();
    if heading_chars.len() < marker_chars {
        return None;
    }
    let suffix: String = heading_chars[marker_chars..].iter().collect();
    let suffix_trimmed = suffix.trim();
    if suffix_trimmed.is_empty() {
        return Some(String::new());
    }
    let mut chars = suffix_trimmed.chars();
    let first = chars.next()?;
    if !matches!(first, ':' | '：' | '-' | '—') {
        return None;
    }
    let rest: String = chars.collect();
    Some(
        rest.trim_matches(|ch: char| {
            ch.is_whitespace() || matches!(ch, ':' | '：' | '-' | '—')
        })
        .to_string(),
    )
}

pub fn is_tool_call(record: &Value) -> bool {
    if completed_tool_item(record).is_some() {
        return true;
    }
    if jstr(record, "type") != Some("response_item") {
        return false;
    }
    let kind = jget(record, "payload").and_then(|payload| jstr(payload, "type"));
    matches!(kind, Some("function_call") | Some("custom_tool_call"))
}

pub fn is_conversation_item(record: &Value) -> bool {
    jstr(record, "type") == Some("response_item") || completed_tool_item(record).is_some()
}

pub fn completed_tool_item(record: &Value) -> Option<&Value> {
    if jstr(record, "type") != Some("event_msg") {
        return None;
    }
    let payload = jget(record, "payload")?;
    if jstr(payload, "type") != Some("item_completed") {
        return None;
    }
    let item = jget(payload, "item").unwrap_or(payload);
    let kind = normalized_item_kind(jstr(item, "type"));
    if kind != "command_execution" && kind != "file_change" && kind != "mcp_tool_call" {
        return None;
    }
    Some(item)
}

pub fn normalized_item_kind(raw: Option<&str>) -> String {
    let value = raw.unwrap_or("").replace('-', "_").to_lowercase();
    match value.as_str() {
        "commandexecution" | "command_execution" => "command_execution".to_string(),
        "filechange" | "file_change" => "file_change".to_string(),
        "mcptoolcall" | "mcp_tool_call" => "mcp_tool_call".to_string(),
        _ => value,
    }
}

pub fn tool_input(value: Option<&Value>) -> Value {
    match value {
        None => json!({}),
        Some(value @ Value::Object(_)) => value.clone(),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(parsed) => parsed,
            Err(_) => Value::String(text.clone()),
        },
        Some(value) => value.clone(),
    }
}

pub fn stringify(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) => String::new(),
        Some(value) => json_compact(value),
    }
}

pub fn command_text(value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    if let Some(text) = value.as_str() {
        return text.to_string();
    }
    if let Some(array) = value.as_array() {
        let parts: Vec<&str> = array.iter().filter_map(Value::as_str).collect();
        if parts.len() >= 3 && (parts[1] == "-lc" || parts[1] == "-c") {
            return parts[2..].join(" ");
        }
        return parts.join(" ");
    }
    stringify(Some(value))
}

pub fn role_from(raw: Option<&str>) -> MessageRole {
    match raw {
        Some("user") => MessageRole::User,
        Some("assistant") => MessageRole::Assistant,
        Some("system") => MessageRole::System,
        Some("tool") => MessageRole::Tool,
        _ => MessageRole::Unknown,
    }
}

pub fn text_parts(content: Option<&Value>) -> Vec<ContentPart> {
    let Some(content) = content else {
        return Vec::new();
    };
    if let Some(text) = content.as_str() {
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![ContentPart::Text { text: text.to_string() }]
        };
    }
    let Some(blocks) = content.as_array() else {
        return Vec::new();
    };
    let mut parts = Vec::new();
    for block in blocks {
        if let Some(text) = block.as_str() {
            if !text.is_empty() {
                parts.push(ContentPart::Text { text: text.to_string() });
                continue;
            }
        }
        let kind = jstr(block, "type");
        if kind.is_none() || matches!(kind, Some("input_text") | Some("output_text") | Some("text"))
        {
            if let Some(text) = jstr(block, "text") {
                if !text.is_empty() {
                    parts.push(ContentPart::Text { text: text.to_string() });
                    continue;
                }
            }
        }
        if let Some(text) = jstr(block, "text") {
            if !text.is_empty() {
                parts.push(ContentPart::Text { text: text.to_string() });
                continue;
            }
        }
        parts.push(ContentPart::Unknown {
            kind: kind.unwrap_or("content").to_string(),
            raw: block.clone(),
        });
    }
    parts
}

pub fn reasoning_text(payload: &Value) -> String {
    if let Some(text) = jstr(payload, "text") {
        if !text.is_empty() {
            return text.to_string();
        }
    }
    let mut pieces: Vec<String> = Vec::new();
    for key in ["summary", "content"] {
        let value = jget(payload, key);
        if let Some(text) = value.and_then(Value::as_str) {
            if !text.is_empty() {
                pieces.push(text.to_string());
            }
        }
        if let Some(blocks) = value.and_then(Value::as_array) {
            for block in blocks {
                if let Some(text) = block.as_str() {
                    if !text.is_empty() {
                        pieces.push(text.to_string());
                    }
                }
                if let Some(text) = jstr(block, "text") {
                    if !text.is_empty() {
                        pieces.push(text.to_string());
                    }
                }
            }
        }
    }
    pieces.join("\n")
}

fn metadata_for(payload: &Value, record_type: &str, payload_type: &str) -> BTreeMap<String, Value> {
    let mut metadata: BTreeMap<String, Value> = payload
        .as_object()
        .map(|object| {
            object
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    metadata.insert("recordType".to_string(), Value::String(record_type.to_string()));
    metadata.insert("payloadType".to_string(), Value::String(payload_type.to_string()));
    metadata
}

pub struct ConversationBuilder {
    pub session_id: String,
    pub seen_calls: HashSet<String>,
    pub finished_calls: HashSet<String>,
}

impl ConversationBuilder {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            seen_calls: HashSet::new(),
            finished_calls: HashSet::new(),
        }
    }

    pub fn messages(&mut self, record: &Value, start_ordinal: usize) -> Vec<Message> {
        if let Some(item) = completed_tool_item(record) {
            return self.item_messages(item, record, start_ordinal);
        }
        if jstr(record, "type") != Some("response_item") {
            return Vec::new();
        }
        let empty = Value::Object(Map::new());
        let payload = jget(record, "payload").unwrap_or(&empty);
        let kind = jstr(payload, "type").unwrap_or("");
        let time = timestamp_of_record(record);
        let metadata = metadata_for(payload, "response_item", kind);
        let id = format!("{}:{}", self.session_id, start_ordinal);

        match kind {
            "message" => {
                let role = role_from(jstr(payload, "role"));
                let mut parts = text_parts(jget(payload, "content"));
                if role == MessageRole::User {
                    let visible: Vec<ContentPart> = parts
                        .into_iter()
                        .filter_map(|part| match part {
                            ContentPart::Text { text } => visible_user_text(&text)
                                .map(|cleaned| ContentPart::Text { text: cleaned }),
                            other => Some(other),
                        })
                        .collect();
                    if visible.is_empty() {
                        return Vec::new();
                    }
                    parts = visible;
                }
                let content_parts = if parts.is_empty() {
                    vec![ContentPart::Unknown { kind: "message".to_string(), raw: payload.clone() }]
                } else {
                    parts
                };
                vec![Message {
                    id,
                    session_id: self.session_id.clone(),
                    ordinal: start_ordinal,
                    role,
                    timestamp: time,
                    model: jstr(payload, "model").map(str::to_string),
                    content_parts,
                    metadata,
                }]
            }
            "reasoning" => {
                let text = reasoning_text(payload);
                let content_parts = if text.is_empty() {
                    vec![ContentPart::Unknown { kind: "reasoning".to_string(), raw: payload.clone() }]
                } else {
                    vec![ContentPart::Reasoning { text }]
                };
                vec![Message {
                    id,
                    session_id: self.session_id.clone(),
                    ordinal: start_ordinal,
                    role: MessageRole::Assistant,
                    timestamp: time,
                    model: None,
                    content_parts,
                    metadata,
                }]
            }
            "function_call" | "custom_tool_call" => {
                let name = jstr(payload, "name").unwrap_or("unknown").to_string();
                let call_id = payload_call_id(payload);
                if let Some(call_id) = &call_id {
                    self.seen_calls.insert(call_id.clone());
                }
                let input = tool_input(
                    jget(payload, "arguments").or_else(|| jget(payload, "input")),
                );
                vec![Message {
                    id,
                    session_id: self.session_id.clone(),
                    ordinal: start_ordinal,
                    role: MessageRole::Assistant,
                    timestamp: time,
                    model: None,
                    content_parts: vec![ContentPart::ToolCall {
                        call: ToolCall { id: call_id, name, input, status: None },
                    }],
                    metadata,
                }]
            }
            "function_call_output" | "custom_tool_call_output" => {
                let call_id = jstr(payload, "call_id").map(str::to_string);
                if let Some(call_id) = &call_id {
                    if self.finished_calls.contains(call_id) {
                        return Vec::new();
                    }
                    self.finished_calls.insert(call_id.clone());
                }
                let output =
                    stringify(jget(payload, "output").or_else(|| jget(payload, "result")));
                let is_error = jbool(payload, "success") == Some(false)
                    || jbool(payload, "is_error") == Some(true)
                    || jstr(payload, "status") == Some("error");
                vec![Message {
                    id,
                    session_id: self.session_id.clone(),
                    ordinal: start_ordinal,
                    role: MessageRole::User,
                    timestamp: time,
                    model: None,
                    content_parts: vec![ContentPart::ToolResult {
                        result: ToolResult {
                            call_id,
                            output,
                            is_error,
                            raw: Some(payload.clone()),
                        },
                    }],
                    metadata,
                }]
            }
            _ => {
                let unknown_kind = if kind.is_empty() { "response_item" } else { kind };
                vec![Message {
                    id,
                    session_id: self.session_id.clone(),
                    ordinal: start_ordinal,
                    role: MessageRole::Unknown,
                    timestamp: time,
                    model: None,
                    content_parts: vec![ContentPart::Unknown {
                        kind: unknown_kind.to_string(),
                        raw: payload.clone(),
                    }],
                    metadata,
                }]
            }
        }
    }

    fn item_messages(
        &mut self,
        item: &Value,
        record: &Value,
        start_ordinal: usize,
    ) -> Vec<Message> {
        let kind = normalized_item_kind(jstr(item, "type"));
        let call_id = payload_call_id(item);
        let time = timestamp_of_record(record);
        let metadata = metadata_for(item, "event_msg", &kind);
        let already_called = call_id
            .as_ref()
            .map(|id| self.seen_calls.contains(id))
            .unwrap_or(false);
        let already_finished = call_id
            .as_ref()
            .map(|id| self.finished_calls.contains(id))
            .unwrap_or(false);
        if already_finished {
            return Vec::new();
        }
        let call = tool_call_from_item(item, &kind, call_id.clone());
        let result = tool_result_from_item(item, &kind, call_id.clone());
        let mut messages = Vec::new();
        if !already_called {
            if let Some(call_id) = &call_id {
                self.seen_calls.insert(call_id.clone());
            }
            messages.push(Message {
                id: format!("{}:{}", self.session_id, start_ordinal),
                session_id: self.session_id.clone(),
                ordinal: start_ordinal,
                role: MessageRole::Assistant,
                timestamp: time,
                model: None,
                content_parts: vec![ContentPart::ToolCall { call }],
                metadata: metadata.clone(),
            });
        }
        if let Some(call_id) = &call_id {
            self.finished_calls.insert(call_id.clone());
        }
        let result_ordinal = start_ordinal + messages.len();
        messages.push(Message {
            id: format!("{}:{}", self.session_id, result_ordinal),
            session_id: self.session_id.clone(),
            ordinal: result_ordinal,
            role: MessageRole::User,
            timestamp: time,
            model: None,
            content_parts: vec![ContentPart::ToolResult { result }],
            metadata,
        });
        messages
    }
}

fn tool_call_from_item(item: &Value, kind: &str, call_id: Option<String>) -> ToolCall {
    match kind {
        "command_execution" => {
            let command = command_text(jget(item, "command"));
            ToolCall {
                id: call_id,
                name: "shell".to_string(),
                input: json!({ "command": command }),
                status: None,
            }
        }
        "file_change" => ToolCall {
            id: call_id,
            name: "apply_patch".to_string(),
            input: jget(item, "changes").cloned().unwrap_or_else(|| item.clone()),
            status: None,
        },
        _ => {
            let name = jstr(item, "tool")
                .or_else(|| jstr(item, "name"))
                .unwrap_or("mcp")
                .to_string();
            let input = jget(item, "arguments")
                .or_else(|| jget(item, "input"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            ToolCall { id: call_id, name, input, status: None }
        }
    }
}

fn tool_result_from_item(item: &Value, kind: &str, call_id: Option<String>) -> ToolResult {
    match kind {
        "command_execution" => {
            let output = stringify(
                jget(item, "aggregated_output")
                    .or_else(|| jget(item, "output"))
                    .or_else(|| jget(item, "stdout")),
            );
            let status = jstr(item, "status");
            let exit = jnum(item, "exit_code");
            let failed = status == Some("failed")
                || status == Some("error")
                || exit.map(|value| value != 0.0).unwrap_or(false);
            ToolResult {
                call_id,
                output,
                is_error: failed,
                raw: Some(item.clone()),
            }
        }
        "file_change" => {
            let output = stringify(
                jget(item, "changes")
                    .or_else(|| jget(item, "stdout"))
                    .or_else(|| Some(item)),
            );
            let status = jstr(item, "status");
            let failed = status == Some("failed") || status == Some("error");
            ToolResult {
                call_id,
                output,
                is_error: failed,
                raw: Some(item.clone()),
            }
        }
        _ => {
            let result = jget(item, "result").or_else(|| jget(item, "output"));
            let output = if let Some(content) = result.and_then(|value| jget(value, "content")) {
                text_parts(Some(content))
                    .into_iter()
                    .filter_map(|part| match part {
                        ContentPart::Text { text } => Some(text),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                stringify(result)
            };
            let failed = jstr(item, "status") == Some("error")
                || result
                    .and_then(|value| jbool(value, "isError"))
                    .unwrap_or(false);
            ToolResult {
                call_id,
                output,
                is_error: failed,
                raw: Some(item.clone()),
            }
        }
    }
}

// MARK: - Running scan state

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexScanState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_user_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_timestamp: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_timestamp: Option<DateTime<Utc>>,
    pub message_count: usize,
    pub tool_call_count: usize,
    pub user_prompt_count: usize,
    pub malformed_lines: usize,
    pub blank_lines: usize,
    pub excerpt: String,
    pub excerpt_parts: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_parent_id: Option<String>,
    pub is_subagent: bool,
    pub seen_call_ids: Vec<String>,
}

impl CodexScanState {
    const EXCERPT_PART_LIMIT: usize = 12;
    const EXCERPT_PART_CHARACTERS: usize = 1_000;

    pub fn absorb(&mut self, record: &Value) {
        if let Some(time) = timestamp_of_record(record) {
            if self.first_timestamp.is_none() {
                self.first_timestamp = Some(time);
            }
            self.last_timestamp = Some(time);
        }
        if let Some(meta) = session_meta(record) {
            if self.session_id.is_none() {
                self.session_id = meta.id;
            }
            if self.cwd.is_none() {
                self.cwd = meta.cwd;
            }
            if self.cli_version.is_none() {
                self.cli_version = meta.cli_version;
            }
            if self.model_provider.is_none() {
                self.model_provider = meta.model_provider;
            }
            if self.first_timestamp.is_none() {
                self.first_timestamp = meta.timestamp;
            }
            if let Some(origin) = meta.origin {
                self.origin_agent = origin.agent.map(|agent| agent.raw().to_string());
                self.origin_id = Some(origin.id);
                self.origin_parent_id = origin.parent_id;
            }
            if self.origin_parent_id.is_none() {
                self.origin_parent_id = meta.parent_id;
            }
            if meta.is_subagent {
                self.is_subagent = true;
            }
            return;
        }
        if jstr(record, "type") == Some("response_item") {
            self.message_count += 1;
            let payload = jget(record, "payload");
            let kind = payload.and_then(|value| jstr(value, "type"));
            if matches!(kind, Some("function_call") | Some("custom_tool_call")) {
                self.tool_call_count += 1;
                if let Some(call_id) = payload.and_then(payload_call_id) {
                    self.seen_call_ids.push(call_id);
                }
            }
            if let Some(text) = first_user_text(record) {
                self.user_prompt_count += 1;
                if self.first_user_text.is_none() {
                    self.first_user_text = Some(text.clone());
                }
                self.append_excerpt(&text);
            } else if kind == Some("message")
                && payload.and_then(|value| jstr(value, "role")) == Some("assistant")
            {
                let empty: Vec<Value> = Vec::new();
                let blocks = payload
                    .and_then(|value| jget(value, "content"))
                    .and_then(Value::as_array)
                    .unwrap_or(&empty);
                for block in blocks {
                    if let Some(text) = jstr(block, "text") {
                        self.append_excerpt(text);
                    }
                }
            }
            return;
        }
        if let Some(item) = completed_tool_item(record) {
            let call_id = payload_call_id(item);
            if let Some(call_id) = &call_id {
                if self.seen_call_ids.contains(call_id) {
                    return;
                }
            }
            self.tool_call_count += 1;
            self.message_count += 1;
            if let Some(call_id) = call_id {
                self.seen_call_ids.push(call_id);
            }
        }
    }

    pub fn note_malformed(&mut self) {
        self.malformed_lines += 1;
    }

    pub fn note_blank(&mut self) {
        self.blank_lines += 1;
    }

    fn append_excerpt(&mut self, text: &str) {
        if self.excerpt_parts >= Self::EXCERPT_PART_LIMIT || text.is_empty() {
            return;
        }
        let piece: String = text.chars().take(Self::EXCERPT_PART_CHARACTERS).collect();
        self.excerpt.push_str(&piece);
        self.excerpt.push('\n');
        self.excerpt_parts += 1;
    }
}
