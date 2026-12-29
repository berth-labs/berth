use super::schema::date_from_epoch_millis;
use crate::models::*;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Maps ZCode message and part rows onto the normalised conversation model.
pub fn map_message(
    id: &str,
    session_id: &str,
    ordinal: usize,
    timestamp: Option<DateTime<Utc>>,
    data: &Value,
    parts: &[Value],
) -> Message {
    let role_text = data.get("role").and_then(Value::as_str).unwrap_or("");
    let role = match role_text {
        "user" => MessageRole::User,
        "assistant" => MessageRole::Assistant,
        "system" => MessageRole::System,
        "tool" => MessageRole::Tool,
        _ => MessageRole::Unknown,
    };
    let model = model_name(data);
    let mut metadata = BTreeMap::new();
    if let Some(object) = data.as_object() {
        for (key, value) in object {
            if key != "role" {
                metadata.insert(key.clone(), value.clone());
            }
        }
    }

    Message {
        id: id.to_string(),
        session_id: session_id.to_string(),
        ordinal,
        role,
        timestamp: timestamp.or_else(|| time_created(data)),
        model,
        content_parts: parts.iter().flat_map(content_parts).collect(),
        metadata,
    }
}

pub fn content_parts(part: &Value) -> Vec<ContentPart> {
    match part.get("type").and_then(Value::as_str) {
        Some("text") => vec![ContentPart::Text {
            text: string_field(part, "text"),
        }],
        Some("reasoning") => vec![ContentPart::Reasoning {
            text: string_field(part, "text"),
        }],
        Some("file") => {
            let path = part
                .get("filename")
                .and_then(Value::as_str)
                .or_else(|| {
                    part.get("source")
                        .and_then(|source| source.get("path"))
                        .and_then(Value::as_str)
                })
                .or_else(|| part.get("url").and_then(Value::as_str))
                .unwrap_or("")
                .to_string();
            let kind = part.get("mime").and_then(Value::as_str).map(str::to_string);
            vec![ContentPart::FileReference {
                file: FileReference { path, kind },
            }]
        }
        Some("tool") => {
            let id = part
                .get("callID")
                .and_then(Value::as_str)
                .or_else(|| part.get("id").and_then(Value::as_str))
                .map(str::to_string);
            let name = part.get("tool").and_then(Value::as_str).map(str::to_string);
            let state = part.get("state").cloned().unwrap_or(Value::Null);
            tool_parts(id, name, state)
        }
        other => vec![ContentPart::Unknown {
            kind: other.unwrap_or("unknown").to_string(),
            raw: part.clone(),
        }],
    }
}

/// Emits a tool call, and a tool result when the state carries output.
fn tool_parts(id: Option<String>, name: Option<String>, state: Value) -> Vec<ContentPart> {
    let status = state
        .get("status")
        .and_then(Value::as_str)
        .map(str::to_string);
    let input = state
        .get("input")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let mut parts = vec![ContentPart::ToolCall {
        call: ToolCall {
            id: id.clone(),
            name: name.unwrap_or_else(|| "tool".to_string()),
            input,
            status: status.clone(),
        },
    }];
    if let Some(output) = output_text(&state) {
        parts.push(ContentPart::ToolResult {
            result: ToolResult {
                call_id: id,
                output,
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
    if let Some(error) = state.get("error").and_then(Value::as_str) {
        return Some(error.to_string());
    }
    None
}

fn model_name(data: &Value) -> Option<String> {
    let model_value = data.get("model");
    let model_id = data
        .get("modelID")
        .and_then(Value::as_str)
        .or_else(|| data.get("modelId").and_then(Value::as_str))
        .or_else(|| {
            model_value
                .and_then(|model| model.get("modelID"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            model_value
                .and_then(|model| model.get("modelId"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            model_value
                .and_then(|model| model.get("id"))
                .and_then(Value::as_str)
        });
    let Some(model_id) = model_id.filter(|value| !value.is_empty()) else {
        return None;
    };
    let provider = data
        .get("providerID")
        .and_then(Value::as_str)
        .or_else(|| data.get("providerId").and_then(Value::as_str))
        .or_else(|| {
            model_value
                .and_then(|model| model.get("providerID"))
                .and_then(Value::as_str)
        })
        .or_else(|| {
            model_value
                .and_then(|model| model.get("providerId"))
                .and_then(Value::as_str)
        })
        .unwrap_or("");
    if provider.is_empty() {
        Some(model_id.to_string())
    } else {
        Some(format!("{provider}/{model_id}"))
    }
}

fn time_created(data: &Value) -> Option<DateTime<Utc>> {
    if let Some(created) = data
        .get("time")
        .and_then(|time| time.get("created"))
        .and_then(Value::as_f64)
    {
        return date_from_epoch_millis(created);
    }
    data.get("time")
        .and_then(Value::as_f64)
        .and_then(date_from_epoch_millis)
}

fn string_field(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}
