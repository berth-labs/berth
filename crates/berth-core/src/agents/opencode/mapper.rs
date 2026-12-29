use super::util::epoch_ms_to_datetime;
use crate::models::*;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub fn v2_message(
    id: String,
    session_id: String,
    ordinal: usize,
    message_type: &str,
    timestamp: Option<DateTime<Utc>>,
    data: Value,
    split_parts: &[Value],
) -> Message {
    let mut metadata: BTreeMap<String, Value> =
        data.as_object().map(|object| object.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    metadata.insert("sourceType".into(), Value::String(message_type.to_string()));
    metadata.remove("content");

    let role: MessageRole;
    let mut parts: Vec<ContentPart> = Vec::new();
    let mut model: Option<String> = None;

    match message_type {
        "user" => {
            role = MessageRole::User;
            if let Some(text) = data.get("text").and_then(Value::as_str) {
                if !text.is_empty() {
                    parts.push(ContentPart::Text { text: text.to_string() });
                }
            }
            if let Some(files) = data.get("files").and_then(Value::as_array) {
                for file in files {
                    let path = file.as_str().or_else(|| file.get("path").and_then(Value::as_str));
                    if let Some(path) = path {
                        parts.push(ContentPart::FileReference {
                            file: FileReference { path: path.to_string(), kind: None },
                        });
                    }
                }
            }
            metadata.remove("text");
            metadata.remove("files");
        }
        "assistant" => {
            role = MessageRole::Assistant;
            model = model_name(data.get("model"));
            let inline: Vec<Value> =
                data.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
            let combined = assistant_parts(split_parts, &inline);
            parts = combined.iter().flat_map(v2_content_parts).collect();
        }
        "system" | "synthetic" => {
            role = MessageRole::System;
            let text = data.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            parts.push(ContentPart::Text { text });
            metadata.remove("text");
        }
        "compaction" => {
            role = MessageRole::System;
            let text = data.get("summary").and_then(Value::as_str).unwrap_or("").to_string();
            parts.push(ContentPart::Text { text });
            metadata.remove("summary");
        }
        other => {
            role = MessageRole::System;
            parts.push(ContentPart::Unknown { kind: other.to_string(), raw: data.clone() });
        }
    }

    let timestamp = timestamp.or_else(|| {
        epoch_ms_to_datetime(
            data.get("time")
                .and_then(|time| time.get("created"))
                .and_then(Value::as_f64),
        )
    });

    Message {
        id,
        session_id,
        ordinal,
        role,
        timestamp,
        model,
        content_parts: parts,
        metadata,
    }
}

pub fn legacy_message(
    id: String,
    session_id: String,
    ordinal: usize,
    timestamp: Option<DateTime<Utc>>,
    data: Value,
    parts: &[Value],
) -> Message {
    let role_text = data.get("role").and_then(Value::as_str).unwrap_or("");
    let role = match role_text {
        "user" => MessageRole::User,
        "assistant" => MessageRole::Assistant,
        "system" => MessageRole::System,
        "tool" => MessageRole::Tool,
        "unknown" => MessageRole::Unknown,
        _ => MessageRole::Unknown,
    };
    let provider = data.get("providerID").and_then(Value::as_str);
    let model_id = data
        .get("modelID")
        .and_then(Value::as_str)
        .or_else(|| data.get("model").and_then(Value::as_str));
    let model = model_id.map(|id| match provider {
        Some(provider) => format!("{provider}/{id}"),
        None => id.to_string(),
    });

    let mut metadata: BTreeMap<String, Value> =
        data.as_object().map(|object| object.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    metadata.insert("storageTable".into(), Value::String("message".into()));
    metadata.remove("role");

    Message {
        id,
        session_id,
        ordinal,
        role,
        timestamp,
        model,
        content_parts: parts.iter().flat_map(legacy_parts).collect(),
        metadata,
    }
}

fn assistant_parts(split_parts: &[Value], inline: &[Value]) -> Vec<Value> {
    if split_parts.is_empty() {
        return inline.to_vec();
    }
    let mut combined = split_parts.to_vec();
    for item in inline {
        if !split_parts.iter().any(|split| parts_match(split, item)) {
            combined.push(item.clone());
        }
    }
    combined
}

fn parts_match(lhs: &Value, rhs: &Value) -> bool {
    let left_type = lhs.get("type").and_then(Value::as_str);
    let right_type = rhs.get("type").and_then(Value::as_str);
    if left_type != right_type {
        return false;
    }
    let left_id = lhs
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| lhs.get("callID").and_then(Value::as_str));
    let right_id = rhs
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| rhs.get("callID").and_then(Value::as_str));
    if let (Some(left), Some(right)) = (left_id, right_id) {
        return left == right;
    }
    if let (Some(left), Some(right)) = (
        lhs.get("text").and_then(Value::as_str),
        rhs.get("text").and_then(Value::as_str),
    ) {
        return left == right;
    }
    lhs == rhs
}

fn v2_content_parts(element: &Value) -> Vec<ContentPart> {
    match element.get("type").and_then(Value::as_str) {
        Some("text") => {
            if is_synthetic_or_ignored(element) {
                return Vec::new();
            }
            let text = element.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            vec![ContentPart::Text { text }]
        }
        Some("reasoning") => {
            let text = element
                .get("text")
                .and_then(Value::as_str)
                .or_else(|| element.get("reasoning").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            vec![ContentPart::Reasoning { text }]
        }
        Some("tool") => {
            let id = element
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| element.get("callID").and_then(Value::as_str))
                .map(ToString::to_string);
            let name = element
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| element.get("tool").and_then(Value::as_str))
                .map(ToString::to_string);
            let state = element.get("state").cloned().unwrap_or(Value::Null);
            tool_parts(id, name, state)
        }
        Some("file") => {
            let path = element
                .get("filename")
                .and_then(Value::as_str)
                .or_else(|| element.get("url").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let kind = element.get("mime").and_then(Value::as_str).map(ToString::to_string);
            vec![ContentPart::FileReference { file: FileReference { path, kind } }]
        }
        other => {
            let kind = other.unwrap_or("unknown").to_string();
            vec![ContentPart::Unknown { kind, raw: element.clone() }]
        }
    }
}

fn legacy_parts(part: &Value) -> Vec<ContentPart> {
    match part.get("type").and_then(Value::as_str) {
        Some("text") => {
            if is_synthetic_or_ignored(part) {
                return Vec::new();
            }
            let text = part.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            vec![ContentPart::Text { text }]
        }
        Some("reasoning") => {
            let text = part.get("text").and_then(Value::as_str).unwrap_or("").to_string();
            vec![ContentPart::Reasoning { text }]
        }
        Some("file") => {
            let path = part
                .get("filename")
                .and_then(Value::as_str)
                .or_else(|| part.get("url").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let kind = part.get("mime").and_then(Value::as_str).map(ToString::to_string);
            vec![ContentPart::FileReference { file: FileReference { path, kind } }]
        }
        Some("tool") => {
            let id = part
                .get("callID")
                .and_then(Value::as_str)
                .or_else(|| part.get("id").and_then(Value::as_str))
                .map(ToString::to_string);
            let name = part.get("tool").and_then(Value::as_str).map(ToString::to_string);
            let state = part.get("state").cloned().unwrap_or(Value::Null);
            tool_parts(id, name, state)
        }
        other => {
            let kind = other.unwrap_or("unknown").to_string();
            vec![ContentPart::Unknown { kind, raw: part.clone() }]
        }
    }
}

fn tool_parts(id: Option<String>, name: Option<String>, state: Value) -> Vec<ContentPart> {
    let status = state.get("status").and_then(Value::as_str).map(ToString::to_string);
    let mut parts = vec![ContentPart::ToolCall {
        call: ToolCall {
            id: id.clone(),
            name: name.unwrap_or_else(|| "tool".to_string()),
            input: state.get("input").cloned().unwrap_or_else(|| Value::Object(Map::new())),
            status: status.clone(),
        },
    }];
    let output = output_text(&state);
    if output.is_some() || status.as_deref() == Some("completed") || status.as_deref() == Some("error") {
        parts.push(ContentPart::ToolResult {
            result: ToolResult {
                call_id: id,
                output: output.unwrap_or_default(),
                is_error: status.as_deref() == Some("error"),
                raw: Some(state),
            },
        });
    }
    parts
}

fn output_text(state: &Value) -> Option<String> {
    if let Some(output) = state.get("output").and_then(Value::as_str) {
        return Some(output.to_string());
    }
    let blocks = state.get("content").and_then(Value::as_array)?;
    let texts: Vec<&str> = blocks.iter().filter_map(|block| block.get("text").and_then(Value::as_str)).collect();
    if texts.is_empty() {
        None
    } else {
        Some(texts.join("\n"))
    }
}

fn is_synthetic_or_ignored(part: &Value) -> bool {
    part.get("synthetic").and_then(Value::as_bool) == Some(true)
        || part.get("ignored").and_then(Value::as_bool) == Some(true)
}

fn model_name(value: Option<&Value>) -> Option<String> {
    let value = value?;
    if let Some(text) = value.as_str() {
        return Some(text.to_string());
    }
    let id = value.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() {
        return None;
    }
    let provider = value.get("providerID").and_then(Value::as_str).unwrap_or("");
    Some(if provider.is_empty() {
        id.to_string()
    } else {
        format!("{provider}/{id}")
    })
}
