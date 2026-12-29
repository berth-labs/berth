use crate::models::*;
use crate::util::truncate_chars;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

// MARK: - Deterministic IDs

pub(crate) fn deterministic_seed(source: AgentKind, origin_id: &str, role: &str) -> String {
    format!("{}:{}:{}", source.raw(), origin_id, role)
}

/// UUID-shaped id derived from `seed`.
pub(crate) fn deterministic_uuid(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub(crate) fn deterministic_session_id(source: AgentKind, origin_id: &str) -> String {
    deterministic_uuid(&deterministic_seed(source, origin_id, "session"))
}

pub(crate) fn origin_id_from_composite_id(id: &str) -> String {
    if let Some(pos) = id.rfind('/') {
        return id[pos + 1..].to_string();
    }
    if let Some(pos) = id.find(':') {
        return id[pos + 1..].to_string();
    }
    id.to_string()
}

// MARK: - Origin marker

const ORIGIN_METADATA_KEY: &str = "berth_origin";
const LEGACY_CLAUDE_KEY: &str = "claude_code_origin";
const LEGACY_CLAUDE_PARENT_KEY: &str = "claude_code_parent";

pub(crate) type ParsedOrigin = (Option<AgentKind>, String, Option<String>);

pub(crate) fn origin_marker_metadata(
    agent: AgentKind,
    id: &str,
    parent_id: Option<&str>,
    is_subagent: bool,
) -> Map<String, Value> {
    let mut origin = Map::new();
    origin.insert("agent".to_string(), Value::String(agent.raw().to_string()));
    origin.insert("id".to_string(), Value::String(id.to_string()));
    if let Some(parent) = parent_id {
        origin.insert("parent".to_string(), Value::String(parent.to_string()));
    }
    let mut metadata = Map::new();
    metadata.insert(ORIGIN_METADATA_KEY.to_string(), Value::Object(origin));
    metadata.insert("is_subagent".to_string(), Value::Bool(is_subagent));
    if agent == AgentKind::ClaudeCode {
        metadata.insert(LEGACY_CLAUDE_KEY.to_string(), Value::String(id.to_string()));
        if let Some(parent) = parent_id {
            metadata.insert(LEGACY_CLAUDE_PARENT_KEY.to_string(), Value::String(parent.to_string()));
        }
    }
    metadata
}

pub(crate) fn parse_origin_object(object: &Map<String, Value>) -> Option<ParsedOrigin> {
    if let Some(origin) = object.get(ORIGIN_METADATA_KEY) {
        if let Some(inner) = origin.as_object() {
            if let Some(id) = inner.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let agent = inner.get("agent").and_then(Value::as_str).and_then(AgentKind::from_raw);
                let parent = inner.get("parent").and_then(Value::as_str).map(str::to_string);
                return Some((agent, id.to_string(), parent));
            }
        }
        if let Some(id) = origin.as_str().filter(|s| !s.is_empty()) {
            return Some((None, id.to_string(), None));
        }
    }
    if let Some(id) = object.get(LEGACY_CLAUDE_KEY).and_then(Value::as_str).filter(|s| !s.is_empty()) {
        let parent = object
            .get(LEGACY_CLAUDE_PARENT_KEY)
            .and_then(Value::as_str)
            .map(str::to_string);
        return Some((Some(AgentKind::ClaudeCode), id.to_string(), parent));
    }
    None
}

pub(crate) fn parse_origin_json(json_text: Option<&str>) -> Option<ParsedOrigin> {
    let text = json_text?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    let object = parsed.as_object()?;
    parse_origin_object(object)
}

pub(crate) fn compact_text(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

// MARK: - Conversation normalizer

#[derive(Debug, Clone)]
pub(crate) struct NormalizedTool {
    pub(crate) call_id: String,
    pub(crate) name: String,
    pub(crate) input: Value,
    pub(crate) output: String,
    pub(crate) is_error: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct NormalizedTurn {
    pub(crate) role: MessageRole,
    pub(crate) timestamp: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    pub(crate) model: Option<String>,
    pub(crate) texts: Vec<String>,
    pub(crate) reasoning: Vec<String>,
    pub(crate) tools: Vec<NormalizedTool>,
    #[allow(dead_code)]
    pub(crate) source_ordinal: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NormalizedConversation {
    pub(crate) turns: Vec<NormalizedTurn>,
    pub(crate) skipped: BTreeMap<String, usize>,
    pub(crate) user_prompt_count: usize,
    pub(crate) tool_call_count: usize,
}

pub(crate) fn object_input(input: &Value) -> Value {
    match input {
        Value::Object(_) => input.clone(),
        Value::String(text) => {
            let mut map = Map::new();
            map.insert("input".to_string(), Value::String(text.clone()));
            Value::Object(map)
        }
        other => {
            let mut map = Map::new();
            map.insert("input".to_string(), other.clone());
            Value::Object(map)
        }
    }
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

pub(crate) fn normalize_conversation(messages: &[Message]) -> NormalizedConversation {
    let mut turns: Vec<NormalizedTurn> = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let mut user_prompts = 0usize;
    let mut tool_count = 0usize;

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
                                pending.insert(call_id.clone(), (result.output.clone(), result.is_error));
                            }
                        }
                        ContentPart::FileReference { .. } => skip(&mut skipped, "file reference"),
                        ContentPart::ToolCall { .. } | ContentPart::Reasoning { .. } => {
                            skip(&mut skipped, "unexpected part in user record");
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
                                .unwrap_or_else(|| format!("call-{}-{}", ordinal, calls.len()));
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
            other => {
                skip(&mut skipped, &format!("{} message", role_raw(other)));
            }
        }
    }

    for turn in &mut turns {
        for tool in &mut turn.tools {
            if let Some((output, is_error)) = pending.get(&tool.call_id) {
                tool.output = output.clone();
                tool.is_error = *is_error;
            }
            tool_count += 1;
        }
    }

    NormalizedConversation {
        turns,
        skipped,
        user_prompt_count: user_prompts,
        tool_call_count: tool_count,
    }
}

// MARK: - JSON numbers

pub(crate) fn json_number_i64(value: i64) -> Value {
    Value::Number(Number::from(value))
}

// MARK: - Text / time helpers

pub(crate) fn nonempty(text: Option<&str>) -> Option<String> {
    let trimmed = text?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub(crate) fn preview_line(text: &str, limit: usize) -> String {
    let first = text
        .split(|c: char| {
            matches!(
                c,
                '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
            )
        })
        .find(|piece| !piece.is_empty())
        .unwrap_or("");
    let trimmed = first.trim();
    if trimmed.chars().count() > limit {
        let mut out: String = trimmed.chars().take(limit).collect();
        out.push('…');
        out
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn truncated(text: &str, limit: usize) -> String {
    truncate_chars(text, limit)
}

pub(crate) fn parse_timestamp(text: &str) -> Option<DateTime<Utc>> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(date) = parse_iso(trimmed) {
        return Some(date);
    }
    let iso = trimmed.replacen(' ', "T", 1);
    if let Some(date) = parse_iso(&iso) {
        return Some(date);
    }
    for format in [
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%:z",
        "%Y-%m-%d %H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%z",
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%:z",
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%dT%H:%M:%S%z",
    ] {
        if let Ok(date) = DateTime::parse_from_str(trimmed, format) {
            return Some(date.with_timezone(&Utc));
        }
        if let Ok(date) = DateTime::parse_from_str(&iso, format) {
            return Some(date.with_timezone(&Utc));
        }
    }
    for format in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
        if let Ok(naive) = NaiveDateTime::parse_from_str(&iso, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    None
}

fn parse_iso(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text).ok().map(|date| date.with_timezone(&Utc))
}

pub(crate) fn date_from_epoch(value: Option<i64>) -> Option<DateTime<Utc>> {
    let value = value?;
    if value <= 0 {
        return None;
    }
    if value > 10_000_000_000 {
        let seconds = value / 1_000;
        let nanos = ((value % 1_000) * 1_000_000) as u32;
        DateTime::<Utc>::from_timestamp(seconds, nanos)
    } else {
        DateTime::<Utc>::from_timestamp(value, 0)
    }
}

pub(crate) fn epoch_millis(date: Option<&DateTime<Utc>>) -> i64 {
    let Some(date) = date else { return 0 };
    let interval = date.timestamp() as f64 + f64::from(date.timestamp_subsec_nanos()) / 1_000_000_000.0;
    (interval * 1_000.0).round() as i64
}

pub(crate) fn epoch_seconds(date: &DateTime<Utc>) -> f64 {
    date.timestamp() as f64 + f64::from(date.timestamp_subsec_nanos()) / 1_000_000_000.0
}

pub(crate) fn distant_past() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(-62_135_596_800, 0).unwrap_or(DateTime::<Utc>::UNIX_EPOCH)
}

pub(crate) fn file_stat(path: &std::path::Path) -> Option<(i64, DateTime<Utc>)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta
        .modified()
        .ok()
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(distant_past);
    Some((meta.len() as i64, modified))
}

pub(crate) fn sha256_string(value: &str) -> String {
    crate::util::sha256_string(value)
}
