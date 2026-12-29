use crate::models::*;
use chrono::{DateTime, TimeZone, Utc};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub const ALPHABET: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Converts a millisecond epoch value to a datetime. Non-positive and missing values map to None.
pub fn epoch_ms_to_datetime(value: Option<f64>) -> Option<DateTime<Utc>> {
    let value = value?;
    if !(value > 0.0) || !value.is_finite() {
        return None;
    }
    let millis = value.round() as i64;
    Utc.timestamp_millis_opt(millis).single()
}

/// Milliseconds since the Unix epoch, rounded.
pub fn millis(date: Option<DateTime<Utc>>) -> i64 {
    match date {
        None => 0,
        Some(date) => {
            let seconds = date.timestamp() as f64;
            let nanos = date.timestamp_subsec_nanos() as f64;
            (seconds * 1000.0 + nanos / 1_000_000.0).round() as i64
        }
    }
}

/// SHA-256 based identifier in OpenCode's `prefix_26alphanumerics` shape.
pub fn identifier(prefix: &str, seed: &str) -> String {
    prefixed_id(prefix, seed, 26)
}

pub fn prefixed_id(prefix: &str, seed: &str, length: usize) -> String {
    let digest = crate::util::sha256_bytes(seed.as_bytes());
    let bytes = hex::decode(digest).unwrap_or_default();
    let mut body = String::with_capacity(length);
    for index in 0..length {
        let byte = bytes.get(index % bytes.len().max(1)).copied().unwrap_or(0) as usize;
        body.push(ALPHABET[byte % ALPHABET.len()] as char);
    }
    format!("{prefix}_{body}")
}

pub fn deterministic_seed(source: AgentKind, origin_id: &str, role: &str) -> String {
    format!("{}:{}:{}", source.raw(), origin_id, role)
}

/// SHA-1 for OpenCode project ids.
pub fn sha1_hex(text: &str) -> String {
    let digest = sha1(text.as_bytes());
    let mut out = String::with_capacity(40);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = Vec::with_capacity(data.len() + 72);
    message.extend_from_slice(data);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, slot) in w.iter_mut().take(16).enumerate() {
            *slot = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// The bare origin id from a Berth composite id. Mirrors MigrationValidator.originId.
pub fn origin_id_from_composite(id: &str) -> String {
    if let Some(slash) = id.rfind('/') {
        return id[slash + 1..].to_string();
    }
    if let Some(colon) = id.find(':') {
        return id[colon + 1..].to_string();
    }
    id.to_string()
}

/// Legacy writer compatibility: only strips a slash-qualified id.
pub fn legacy_origin_identifier(composite_id: &str) -> String {
    if let Some(slash) = composite_id.rfind('/') {
        return composite_id[slash + 1..].to_string();
    }
    composite_id.to_string()
}

pub fn last_path_component(path: &str) -> String {
    let path = std::path::Path::new(path);
    match path.file_name() {
        Some(name) => name.to_string_lossy().to_string(),
        None => path.to_string_lossy().to_string(),
    }
}

pub fn slug(session: &SessionSummary) -> String {
    let hash = crate::util::sha256_string(&session.id);
    let hash_prefix: String = hash.chars().take(8).collect();
    let mut normalized = String::new();
    for ch in session.title.to_lowercase().chars() {
        if ch.is_alphabetic() || ch.is_numeric() {
            normalized.push(ch);
        } else {
            normalized.push('-');
        }
    }
    let words: Vec<&str> = normalized.split('-').filter(|part| !part.is_empty()).take(6).collect();
    let joined = words.join("-");
    let words_prefix: String = joined.chars().take(30).collect();
    format!("{hash_prefix}-{words_prefix}")
}

pub fn model_display_name(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with('{') {
        if let Ok(value) = serde_json::from_str::<Value>(raw) {
            let model_id = value.get("id").and_then(Value::as_str).unwrap_or("");
            let provider = value.get("providerID").and_then(Value::as_str).unwrap_or("");
            if model_id.is_empty() {
                return None;
            }
            return Some(if provider.is_empty() {
                model_id.to_string()
            } else {
                format!("{provider}/{model_id}")
            });
        }
    }
    Some(raw.to_string())
}

pub struct ParsedOrigin {
    pub agent: Option<AgentKind>,
    pub id: String,
    pub parent_id: Option<String>,
}

pub fn origin_metadata(agent: AgentKind, id: &str, parent_id: Option<&str>, is_subagent: bool) -> Value {
    let mut origin = Map::new();
    origin.insert("agent".into(), Value::String(agent.raw().into()));
    origin.insert("id".into(), Value::String(id.into()));
    if let Some(parent) = parent_id {
        origin.insert("parent".into(), Value::String(parent.into()));
    }
    let mut metadata = Map::new();
    metadata.insert("berth_origin".into(), Value::Object(origin));
    metadata.insert("is_subagent".into(), Value::Bool(is_subagent));
    if agent == AgentKind::ClaudeCode {
        metadata.insert("claude_code_origin".into(), Value::String(id.into()));
        if let Some(parent) = parent_id {
            metadata.insert("claude_code_parent".into(), Value::String(parent.into()));
        }
    }
    Value::Object(metadata)
}

pub fn parse_origin_metadata(metadata: &Map<String, Value>) -> Option<ParsedOrigin> {
    if let Some(origin) = metadata.get("berth_origin") {
        if let Some(object) = origin.as_object() {
            if let Some(id) = object.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
                let agent = object.get("agent").and_then(Value::as_str).and_then(AgentKind::from_raw);
                let parent_id = object.get("parent").and_then(Value::as_str).map(ToString::to_string);
                return Some(ParsedOrigin { agent, id: id.to_string(), parent_id });
            }
        }
        if let Some(id) = origin.as_str().filter(|id| !id.is_empty()) {
            return Some(ParsedOrigin { agent: None, id: id.to_string(), parent_id: None });
        }
    }
    if let Some(id) = metadata
        .get("claude_code_origin")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
    {
        let parent_id = metadata
            .get("claude_code_parent")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        return Some(ParsedOrigin { agent: Some(AgentKind::ClaudeCode), id: id.to_string(), parent_id });
    }
    None
}

pub fn parse_origin_json(json_text: Option<&str>) -> Option<ParsedOrigin> {
    let json_text = json_text?;
    let parsed: Value = serde_json::from_str(json_text).ok()?;
    let object = parsed.as_object()?;
    parse_origin_metadata(object)
}

pub fn role_raw(role: MessageRole) -> &'static str {
    match role {
        MessageRole::User => "user",
        MessageRole::Assistant => "assistant",
        MessageRole::System => "system",
        MessageRole::Tool => "tool",
        MessageRole::Unknown => "unknown",
    }
}

pub struct NormalizedTool {
    pub call_id: String,
    pub name: String,
    pub input: Value,
    pub output: String,
    pub is_error: bool,
}

pub struct NormalizedTurn {
    pub role: MessageRole,
    pub timestamp: Option<DateTime<Utc>>,
    pub model: Option<String>,
    pub texts: Vec<String>,
    pub reasoning: Vec<String>,
    pub tools: Vec<NormalizedTool>,
    pub source_ordinal: usize,
}

pub struct NormalizedConversation {
    pub turns: Vec<NormalizedTurn>,
    pub skipped: BTreeMap<String, usize>,
}

fn object_input(input: &Value) -> Value {
    match input {
        Value::Object(_) => input.clone(),
        Value::String(text) => {
            let mut object = Map::new();
            object.insert("input".into(), Value::String(text.clone()));
            Value::Object(object)
        }
        other => {
            let mut object = Map::new();
            object.insert("input".into(), other.clone());
            Value::Object(object)
        }
    }
}

pub fn normalize_conversation(messages: &[Message]) -> NormalizedConversation {
    let mut turns: Vec<NormalizedTurn> = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending: std::collections::HashMap<String, (String, bool)> = std::collections::HashMap::new();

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
