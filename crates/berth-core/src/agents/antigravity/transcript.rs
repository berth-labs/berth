use super::common::{nonempty, normalize_conversation, parse_timestamp, truncated};
use crate::agents::CoreResult;
use crate::models::*;
use crate::util::read_jsonl_complete_lines;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub(crate) struct TranscriptScan {
    pub(crate) messages: Vec<Message>,
    pub(crate) first_user_text: Option<String>,
    pub(crate) first_timestamp: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) last_timestamp: Option<chrono::DateTime<chrono::Utc>>,
    pub(crate) tool_call_count: usize,
    pub(crate) user_prompt_count: usize,
    pub(crate) search_text: String,
    pub(crate) is_side_question: bool,
    pub(crate) model: Option<String>,
    pub(crate) issues: Vec<SourceIssue>,
}

pub(crate) fn exists(at: &Path) -> bool {
    at.exists()
}

pub(crate) fn scan(url: &Path, session_id: &str) -> CoreResult<TranscriptScan> {
    let (records, issues) = load_records(url)?;
    let messages = map_records(&records, session_id);
    let first_user = messages
        .iter()
        .find(|message| message.role == MessageRole::User)
        .and_then(|message| {
            message.content_parts.iter().find_map(|part| match part {
                ContentPart::Text { text } => Some(text.clone()),
                _ => None,
            })
        });
    let normalized = normalize_conversation(&messages);
    let joined = normalized
        .turns
        .iter()
        .flat_map(|turn| turn.texts.iter().cloned())
        .collect::<Vec<String>>()
        .join("\n");
    let excerpt = truncated(&joined, 2_000);
    let model = messages.iter().filter_map(|message| message.model.clone()).last();
    let side = is_side_question(first_user.as_deref(), &records);
    Ok(TranscriptScan {
        first_timestamp: messages.first().and_then(|message| message.timestamp),
        last_timestamp: messages.last().and_then(|message| message.timestamp),
        first_user_text: first_user,
        tool_call_count: normalized.tool_call_count,
        user_prompt_count: normalized.user_prompt_count,
        search_text: excerpt,
        is_side_question: side,
        model,
        issues,
        messages,
    })
}

#[allow(dead_code)]
pub(crate) fn messages_at(url: &Path, session_id: &str) -> CoreResult<Vec<Message>> {
    Ok(scan(url, session_id)?.messages)
}

pub(crate) fn is_side_question_at(url: &Path) -> bool {
    scan(url, "probe").map(|result| result.is_side_question).unwrap_or(false)
}

/// Last line for a given `step_index` wins. Records without an index keep file order after indexed steps.
pub(crate) fn load_records(url: &Path) -> CoreResult<(Vec<Value>, Vec<SourceIssue>)> {
    let mut by_index: BTreeMap<i64, Value> = BTreeMap::new();
    let mut unindexed: Vec<Value> = Vec::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    read_jsonl_complete_lines(url, 0, |bytes, start_offset, _end_offset| {
        if bytes.iter().all(|byte| matches!(byte, 0x20 | 0x09 | 0x0D)) {
            return Ok(true);
        }
        match serde_json::from_slice::<Value>(bytes) {
            Ok(record) => {
                if record.is_object() {
                    if let Some(index) = step_index(&record) {
                        by_index.insert(index, record);
                    } else {
                        unindexed.push(record);
                    }
                } else {
                    issues.push(SourceIssue::new(
                        "malformed-jsonl",
                        "Transcript line is not a JSON object.",
                        Some(start_offset),
                        Some(preview_bytes(bytes)),
                    ));
                }
            }
            Err(_) => {
                issues.push(SourceIssue::new(
                    "malformed-jsonl",
                    "Transcript line could not be decoded.",
                    Some(start_offset),
                    Some(preview_bytes(bytes)),
                ));
            }
        }
        Ok(true)
    })?;
    let mut records: Vec<Value> = by_index.into_values().collect();
    records.extend(unindexed);
    Ok((records, issues))
}

fn preview_bytes(bytes: &[u8]) -> String {
    let end = bytes.len().min(160);
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

pub(crate) fn map_records(records: &[Value], session_id: &str) -> Vec<Message> {
    let mut messages: Vec<Message> = Vec::new();
    let mut pending_calls: Vec<(String, String)> = Vec::new();

    for record in records {
        let record_type = record
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_uppercase();
        let timestamp = record
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(parse_timestamp);
        let model = record.get("model").and_then(Value::as_str).and_then(|text| nonempty(Some(text)));
        let ordinal = messages.len();
        let metadata = step_metadata(record);

        match record_type.as_str() {
            "USER_INPUT" => {
                let content = record.get("content").and_then(Value::as_str).unwrap_or("");
                let text = unwrap_user_request(content);
                messages.push(Message {
                    id: format!("{}:{}", session_id, ordinal),
                    session_id: session_id.to_string(),
                    ordinal,
                    role: MessageRole::User,
                    timestamp,
                    model,
                    content_parts: if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![ContentPart::Text { text }]
                    },
                    metadata,
                });
            }
            "PLANNER_RESPONSE" => {
                let mut parts: Vec<ContentPart> = Vec::new();
                if let Some(thinking) = record
                    .get("thinking")
                    .and_then(Value::as_str)
                    .and_then(|text| nonempty(Some(text)))
                {
                    parts.push(ContentPart::Reasoning { text: thinking });
                }
                if let Some(content) = record
                    .get("content")
                    .and_then(Value::as_str)
                    .and_then(|text| nonempty(Some(text)))
                {
                    parts.push(ContentPart::Text { text: content });
                }
                let calls = tool_calls(record, step_index(record).unwrap_or(ordinal as i64));
                for call in calls {
                    let pending_key = call.id.clone().unwrap_or_else(|| call.name.clone());
                    let pending_name = call.name.clone();
                    pending_calls.push((pending_key, pending_name));
                    parts.push(ContentPart::ToolCall { call });
                }
                messages.push(Message {
                    id: format!("{}:{}", session_id, ordinal),
                    session_id: session_id.to_string(),
                    ordinal,
                    role: MessageRole::Assistant,
                    timestamp,
                    model,
                    content_parts: parts,
                    metadata,
                });
            }
            "GENERIC" => {
                let matched = if pending_calls.is_empty() { None } else { Some(pending_calls.remove(0)) };
                let status = record
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_uppercase();
                let error_text = record
                    .get("error")
                    .and_then(Value::as_str)
                    .and_then(|text| nonempty(Some(text)));
                let output = match record.get("content").and_then(Value::as_str) {
                    Some(content) => content.to_string(),
                    None => error_text.clone().unwrap_or_default(),
                };
                let is_error = status == "ERROR" || error_text.is_some();
                messages.push(Message {
                    id: format!("{}:{}", session_id, ordinal),
                    session_id: session_id.to_string(),
                    ordinal,
                    role: MessageRole::User,
                    timestamp,
                    model,
                    content_parts: vec![ContentPart::ToolResult {
                        result: ToolResult {
                            call_id: matched.map(|(id, _)| id),
                            output,
                            is_error,
                            raw: None,
                        },
                    }],
                    metadata,
                });
            }
            "CHECKPOINT" => {
                let text = checkpoint_text(record);
                messages.push(Message {
                    id: format!("{}:{}", session_id, ordinal),
                    session_id: session_id.to_string(),
                    ordinal,
                    role: MessageRole::System,
                    timestamp,
                    model,
                    content_parts: if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![ContentPart::Text { text }]
                    },
                    metadata,
                });
            }
            "ERROR_MESSAGE" => {
                let error_text = record
                    .get("error")
                    .and_then(Value::as_str)
                    .and_then(|text| nonempty(Some(text)));
                let content_text = record
                    .get("content")
                    .and_then(Value::as_str)
                    .and_then(|text| nonempty(Some(text)));
                let text = error_text.or(content_text).unwrap_or_else(|| "Error".to_string());
                messages.push(Message {
                    id: format!("{}:{}", session_id, ordinal),
                    session_id: session_id.to_string(),
                    ordinal,
                    role: MessageRole::Assistant,
                    timestamp,
                    model,
                    content_parts: vec![ContentPart::Text { text }],
                    metadata,
                });
            }
            _ => continue,
        }
    }
    messages
}

pub(crate) fn unwrap_user_request(content: &str) -> String {
    let open_tag = "<USER_REQUEST>";
    let close_tag = "</USER_REQUEST>";
    let text: &str = if let Some(open) = content.find(open_tag) {
        let after = &content[open + open_tag.len()..];
        if let Some(close) = after.find(close_tag) {
            &after[..close]
        } else {
            after
        }
    } else if let Some(metadata) = content.find("<ADDITIONAL_METADATA>") {
        &content[..metadata]
    } else {
        content
    };
    text.trim().to_string()
}

pub(crate) fn looks_like_side_question(text: Option<&str>) -> bool {
    let Some(text) = text else { return false };
    let trimmed = text.trim();
    trimmed == "/btw" || trimmed.starts_with("/btw ") || trimmed.starts_with("/btw\n")
}

fn is_side_question(first_user_text: Option<&str>, records: &[Value]) -> bool {
    if looks_like_side_question(first_user_text) {
        return true;
    }
    for record in records {
        let record_type = record.get("type").and_then(Value::as_str).unwrap_or("").to_uppercase();
        if record_type == "USER_INPUT" {
            let content = record.get("content").and_then(Value::as_str).unwrap_or("");
            if looks_like_side_question(Some(&unwrap_user_request(content))) {
                return true;
            }
        }
    }
    false
}

fn tool_calls(record: &Value, step_index: i64) -> Vec<ToolCall> {
    let Some(items) = record.get("tool_calls").and_then(Value::as_array) else { return Vec::new() };
    let mut calls = Vec::new();
    for (offset, item) in items.iter().enumerate() {
        let get_nonempty = |key: &str| -> Option<String> {
            item.get(key).and_then(Value::as_str).and_then(|text| nonempty(Some(text)))
        };
        let name = get_nonempty("name")
            .or_else(|| get_nonempty("tool_name"))
            .or_else(|| get_nonempty("toolName"))
            .unwrap_or_else(|| "tool".to_string());
        let id = get_nonempty("id")
            .or_else(|| get_nonempty("call_id"))
            .or_else(|| get_nonempty("callId"))
            .unwrap_or_else(|| format!("step-{}-{}", step_index, offset));
        calls.push(ToolCall {
            id: Some(id),
            name,
            input: tool_input(item),
            status: None,
        });
    }
    calls
}

fn tool_input(item: &Value) -> Value {
    for key in ["args", "arguments", "arguments_json", "argumentsJson", "input"] {
        if let Some(args) = item.get(key) {
            return decode_maybe_json(args);
        }
    }
    Value::Object(serde_json::Map::new())
}

fn decode_maybe_json(value: &Value) -> Value {
    if let Value::String(text) = value {
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            return parsed;
        }
    }
    value.clone()
}

fn checkpoint_text(record: &Value) -> String {
    if let Some(content) = record
        .get("content")
        .and_then(Value::as_str)
        .and_then(|text| nonempty(Some(text)))
    {
        return content;
    }
    let mut parts: Vec<String> = vec!["Checkpoint".to_string()];
    if let Some(input) = record.get("input_tokens").and_then(Value::as_f64) {
        parts.push(format!("input_tokens={}", input as i64));
    }
    if let Some(output) = record.get("output_tokens").and_then(Value::as_f64) {
        parts.push(format!("output_tokens={}", output as i64));
    }
    parts.join(" ")
}

fn step_metadata(record: &Value) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    for key in ["type", "source", "status", "step_index"] {
        if let Some(value) = record.get(key) {
            metadata.insert(key.to_string(), value.clone());
        }
    }
    metadata
}

fn step_index(record: &Value) -> Option<i64> {
    let value = record.get("step_index")?;
    if let Some(number) = value.as_i64() {
        return Some(number);
    }
    if let Some(number) = value.as_u64() {
        return Some(number as i64);
    }
    if let Some(number) = value.as_f64() {
        return Some(number as i64);
    }
    if let Some(text) = value.as_str() {
        return text.parse::<i64>().ok();
    }
    None
}


