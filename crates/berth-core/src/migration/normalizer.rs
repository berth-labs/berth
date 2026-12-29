use crate::models::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::BTreeMap;

/// One conversation turn after tool results have been folded onto the calls they answer.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedTurn {
    pub role: MessageRole,
    pub timestamp: Option<DateTime<Utc>>,
    pub model: Option<String>,
    pub texts: Vec<String>,
    pub reasoning: Vec<String>,
    pub tools: Vec<NormalizedTool>,
    pub source_ordinal: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedTool {
    pub call_id: String,
    pub name: String,
    pub input: Value,
    pub output: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NormalizedConversation {
    pub turns: Vec<NormalizedTurn>,
    pub skipped: BTreeMap<String, usize>,
    pub user_prompt_count: usize,
    pub tool_call_count: usize,
}

/// Folds a source conversation into user prompts and assistant turns. Tool-result-only user
/// records are attached to the matching call and are not counted as prompts.
pub struct ConversationNormalizer;

impl ConversationNormalizer {
    pub fn normalize(messages: &[Message]) -> NormalizedConversation {
        let mut turns: Vec<NormalizedTurn> = Vec::new();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut pending: BTreeMap<String, (String, bool)> = BTreeMap::new();
        let mut user_prompts = 0usize;
        let mut tools = 0usize;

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
                                    pending.insert(call_id.clone(), (result.output.clone(), result.is_error));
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
                                    input: Self::object_input(call.input.clone()),
                                    output: String::new(),
                                    is_error: false,
                                });
                            }
                            ContentPart::ToolResult { result } => {
                                if let Some(call_id) = &result.call_id {
                                    pending.insert(call_id.clone(), (result.output.clone(), result.is_error));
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
                MessageRole::System => skip(&mut skipped, "system message"),
                MessageRole::Tool => skip(&mut skipped, "tool message"),
                MessageRole::Unknown => skip(&mut skipped, "unknown message"),
            }
        }

        for index in 0..turns.len() {
            for tool_index in 0..turns[index].tools.len() {
                let call_id = turns[index].tools[tool_index].call_id.clone();
                if let Some((output, is_error)) = pending.get(&call_id) {
                    turns[index].tools[tool_index].output = output.clone();
                    turns[index].tools[tool_index].is_error = *is_error;
                }
                tools += 1;
            }
        }

        NormalizedConversation {
            turns,
            skipped,
            user_prompt_count: user_prompts,
            tool_call_count: tools,
        }
    }

    /// Destinations that require a JSON object wrap any other value.
    pub fn object_input(input: Value) -> Value {
        match input {
            Value::Object(_) => input,
            Value::String(text) => {
                let mut map = serde_json::Map::new();
                map.insert("input".to_string(), Value::String(text));
                Value::Object(map)
            }
            other => {
                let mut map = serde_json::Map::new();
                map.insert("input".to_string(), other);
                Value::Object(map)
            }
        }
    }
}
