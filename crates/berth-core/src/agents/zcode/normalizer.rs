use crate::models::*;
use chrono::{DateTime, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// One conversation turn after tool results have been folded onto the calls they answer.
#[derive(Debug, Clone)]
pub struct NormalizedTurn {
    pub role: MessageRole,
    pub timestamp: Option<DateTime<Utc>>,
    pub model: Option<String>,
    pub texts: Vec<String>,
    pub reasoning: Vec<String>,
    pub tools: Vec<NormalizedTool>,
    pub source_ordinal: usize,
}

#[derive(Debug, Clone)]
pub struct NormalizedTool {
    pub call_id: String,
    pub name: String,
    pub input: Value,
    pub output: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NormalizedConversation {
    pub turns: Vec<NormalizedTurn>,
    pub skipped: BTreeMap<String, usize>,
}

/// Folds a source conversation into user prompts and assistant turns. Tool-result-only user
/// records are attached to the matching call and are not counted as prompts.
pub fn normalize(messages: &[Message]) -> NormalizedConversation {
    let mut turns: Vec<NormalizedTurn> = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending: BTreeMap<String, (String, bool)> = BTreeMap::new();

    fn skip(skipped: &mut BTreeMap<String, usize>, reason: &str) {
        *skipped.entry(reason.to_string()).or_insert(0) += 1;
    }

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
                turns.push(NormalizedTurn {
                    role: MessageRole::User,
                    timestamp: message.timestamp,
                    model: message.model.clone(),
                    texts,
                    reasoning: Vec::new(),
                    tools: Vec::new(),
                    source_ordinal: ordinal,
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
                                .unwrap_or_else(|| format!("call-{ordinal}-{}", calls.len()));
                            calls.push(NormalizedTool {
                                call_id: id,
                                name: call.name.clone(),
                                input: object_input(&call.input),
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
                    source_ordinal: ordinal,
                });
            }
            MessageRole::System | MessageRole::Tool | MessageRole::Unknown => {
                skip(&mut skipped, &format!("{} message", role_raw(message.role)));
            }
        }
    }

    for turn in &mut turns {
        for tool in &mut turn.tools {
            if let Some((output, is_error)) = pending.get(&tool.call_id) {
                tool.output = output.clone();
                tool.is_error = *is_error;
            }
        }
    }

    NormalizedConversation { turns, skipped }
}

/// Destinations that require a JSON object wrap any other value.
pub fn object_input(input: &Value) -> Value {
    if input.is_object() {
        return input.clone();
    }
    if let Value::String(text) = input {
        let mut object = Map::new();
        object.insert("input".to_string(), Value::String(text.clone()));
        return Value::Object(object);
    }
    let mut object = Map::new();
    object.insert("input".to_string(), input.clone());
    Value::Object(object)
}

fn role_raw(role: MessageRole) -> &'static str {
    match role {
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::System => "system",
        MessageRole::Tool => "tool",
        MessageRole::Unknown => "unknown",
    }
}
