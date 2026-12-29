use crate::models::AgentKind;
use chrono::{DateTime, TimeZone, Utc};
use rusqlite::types::Value as SqlValue;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Runtime view of a ZCode SQLite store. Readers use the tables and columns that exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ZCodeSchemaProfile {
    pub tables: BTreeSet<String>,
    pub columns: BTreeMap<String, BTreeSet<String>>,
    pub triggers: BTreeSet<String>,
}

impl ZCodeSchemaProfile {
    pub fn has_table(&self, table: &str) -> bool {
        self.tables.contains(table)
    }

    pub fn has_column(&self, column: &str, table: &str) -> bool {
        self.columns
            .get(table)
            .is_some_and(|columns| columns.contains(column))
    }

    pub fn has_trigger(&self, trigger: &str) -> bool {
        self.triggers.contains(trigger)
    }

    pub fn columns_of(&self, table: &str) -> Option<&BTreeSet<String>> {
        self.columns.get(table)
    }

    pub fn has_conversation_tables(&self) -> bool {
        self.has_table("session") && self.has_table("message") && self.has_table("part")
    }

    pub fn summary(&self) -> &'static str {
        if self.has_conversation_tables() {
            "session, message, part"
        } else {
            "No session tables found"
        }
    }
}

pub const CONVERSATION_TABLES: [&str; 3] = ["session", "message", "part"];
pub const SEQUENCE_TRIGGERS: [&str; 2] = ["message_sequence_autofill", "part_sequence_autofill"];

/// Session kinds that Berth lists. Subagent and side-chat rows stay visible.
pub const LISTED_TASK_TYPES: [&str; 5] = [
    "interactive",
    "fork",
    "workflow_parent",
    "subagent_child",
    "selection_side_chat",
];
pub const READABLE_MESSAGE_ROLES: [&str; 2] = ["user", "assistant"];

pub const REQUIRED_SESSION_COLUMNS: [&str; 11] = [
    "id",
    "project_id",
    "parent_id",
    "slug",
    "directory",
    "title",
    "version",
    "time_created",
    "time_updated",
    "task_type",
    "title_source",
];
pub const REQUIRED_MESSAGE_COLUMNS: [&str; 6] = [
    "id",
    "session_id",
    "time_created",
    "time_updated",
    "data",
    "sequence",
];
pub const REQUIRED_PART_COLUMNS: [&str; 7] = [
    "id",
    "message_id",
    "session_id",
    "time_created",
    "time_updated",
    "data",
    "sequence",
];

pub fn is_subagent(task_type: &str, parent_id: Option<&str>) -> bool {
    match task_type {
        "subagent_child" | "selection_side_chat" => true,
        "interactive" | "fork" | "workflow_parent" => false,
        _ => parent_id.is_some(),
    }
}

// MARK: - Identity

fn sha256_raw(seed: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    bytes
}

/// UUID-shaped id derived from `seed`. Used by destinations that expect a UUID file or row id.
pub fn deterministic_uuid(seed: &str) -> String {
    let digest = sha256_raw(seed);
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

pub fn deterministic_seed(source: AgentKind, origin_id: &str, role: &str) -> String {
    format!("{}:{}:{}", source.raw(), origin_id, role)
}

fn is_allowed_character(character: char) -> bool {
    character.is_ascii_lowercase()
        || character.is_ascii_digit()
        || character == '_'
        || character == '-'
}

/// Destination project id derived from a working directory.
/// Absolute paths drop the leading separator so ids match the native store.
pub fn project_id_for_path(path: &str) -> String {
    let lowered = path.to_lowercase();
    let mut collapsed = String::new();
    let mut pending_separator = false;
    for character in lowered.chars() {
        if is_allowed_character(character) {
            if pending_separator && !collapsed.is_empty() {
                collapsed.push('-');
            }
            pending_separator = false;
            collapsed.push(character);
        } else {
            pending_separator = true;
        }
    }
    if collapsed.is_empty() {
        collapsed = "unknown".to_string();
    }
    format!("proj_{collapsed}")
}

pub fn session_id(source: AgentKind, origin_id: &str) -> String {
    format!(
        "sess_{}",
        deterministic_uuid(&deterministic_seed(source, origin_id, "session"))
    )
}

pub fn message_id(source: AgentKind, origin_id: &str, ordinal: usize) -> String {
    format!(
        "msg_{}",
        deterministic_uuid(&deterministic_seed(
            source,
            origin_id,
            &format!("message:{ordinal}")
        ))
    )
}

pub fn part_id(counter: usize, source: AgentKind, origin_id: &str, role: &str) -> String {
    let suffix = deterministic_uuid(&deterministic_seed(source, origin_id, role));
    format!("part_{counter:08}_{suffix}")
}

// MARK: - Origin marker

pub const ORIGIN_METADATA_KEY: &str = "berth_origin";
pub const LEGACY_CLAUDE_KEY: &str = "claude_code_origin";
pub const LEGACY_CLAUDE_PARENT_KEY: &str = "claude_code_parent";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedOrigin {
    pub agent: Option<AgentKind>,
    pub id: String,
    pub parent_id: Option<String>,
}

pub fn origin_object(agent: AgentKind, id: &str, parent_id: Option<&str>) -> Value {
    let mut fields = Map::new();
    fields.insert("agent".into(), Value::String(agent.raw().to_string()));
    fields.insert("id".into(), Value::String(id.to_string()));
    if let Some(parent_id) = parent_id {
        fields.insert("parent".into(), Value::String(parent_id.to_string()));
    }
    Value::Object(fields)
}

pub fn origin_metadata(
    agent: AgentKind,
    id: &str,
    parent_id: Option<&str>,
    is_subagent: bool,
) -> Map<String, Value> {
    let mut metadata = Map::new();
    metadata.insert(
        ORIGIN_METADATA_KEY.to_string(),
        origin_object(agent, id, parent_id),
    );
    metadata.insert("is_subagent".to_string(), Value::Bool(is_subagent));
    // Keep the previous OpenCode key so older readers still recognise Claude copies.
    if agent == AgentKind::ClaudeCode {
        metadata.insert(LEGACY_CLAUDE_KEY.to_string(), Value::String(id.to_string()));
        if let Some(parent_id) = parent_id {
            metadata.insert(
                LEGACY_CLAUDE_PARENT_KEY.to_string(),
                Value::String(parent_id.to_string()),
            );
        }
    }
    metadata
}

/// Reads the origin from session or message metadata. Prefers `berth_origin`, then the
/// legacy Claude key.
pub fn parse_origin(metadata: &Map<String, Value>) -> Option<ParsedOrigin> {
    if let Some(origin) = metadata.get(ORIGIN_METADATA_KEY) {
        if let Some(id) = origin
            .get("id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            let agent = origin
                .get("agent")
                .and_then(Value::as_str)
                .and_then(AgentKind::from_raw);
            let parent_id = origin
                .get("parent")
                .and_then(Value::as_str)
                .map(str::to_string);
            return Some(ParsedOrigin {
                agent,
                id: id.to_string(),
                parent_id,
            });
        }
        if let Some(id) = origin.as_str().filter(|value| !value.is_empty()) {
            return Some(ParsedOrigin {
                agent: None,
                id: id.to_string(),
                parent_id: None,
            });
        }
    }
    if let Some(id) = metadata
        .get(LEGACY_CLAUDE_KEY)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        let parent_id = metadata
            .get(LEGACY_CLAUDE_PARENT_KEY)
            .and_then(Value::as_str)
            .map(str::to_string);
        return Some(ParsedOrigin {
            agent: Some(AgentKind::ClaudeCode),
            id: id.to_string(),
            parent_id,
        });
    }
    None
}

/// The origin id is the key that links a destination row back to its source session.
pub fn origin_id_from_composite_id(id: &str) -> String {
    if let Some(slash) = id.rfind('/') {
        return id[slash + 1..].to_string();
    }
    if let Some(separator) = id.find(':') {
        return id[separator + 1..].to_string();
    }
    id.to_string()
}

// MARK: - Timestamps

/// Converts a millisecond epoch (ZCode stores these) into a UTC timestamp.
pub fn date_from_epoch_millis(value: f64) -> Option<DateTime<Utc>> {
    if !(value > 0.0) {
        return None;
    }
    Utc.timestamp_millis_opt(value as i64).single()
}

pub fn date_from_sql_value(value: &SqlValue) -> Option<DateTime<Utc>> {
    match value {
        SqlValue::Integer(value) => date_from_epoch_millis(*value as f64),
        SqlValue::Real(value) => date_from_epoch_millis(*value),
        _ => None,
    }
}

pub fn millis_from_date(date: Option<&DateTime<Utc>>) -> i64 {
    let Some(date) = date else {
        return 0;
    };
    let seconds = date.timestamp() as f64 + date.timestamp_subsec_nanos() as f64 / 1_000_000_000.0;
    (seconds * 1000.0).round() as i64
}
