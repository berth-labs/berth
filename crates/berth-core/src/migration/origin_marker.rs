use crate::models::AgentKind;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedOrigin {
    pub agent: Option<AgentKind>,
    pub id: String,
    pub parent_id: Option<String>,
}

/// Marks a destination session as a copy of a source session. Duplicate detection and
/// verification both key off this object. OpenCode rows written by earlier versions used
/// `claude_code_origin`; those keys are still read so existing copies stay duplicates.
pub struct OriginMarker;

impl OriginMarker {
    pub const METADATA_KEY: &'static str = "berth_origin";
    pub const LEGACY_CLAUDE_KEY: &'static str = "claude_code_origin";
    pub const LEGACY_CLAUDE_PARENT_KEY: &'static str = "claude_code_parent";

    pub fn object(agent: AgentKind, id: &str, parent_id: Option<&str>) -> Value {
        let mut fields = serde_json::Map::new();
        fields.insert("agent".to_string(), Value::String(agent.raw().to_string()));
        fields.insert("id".to_string(), Value::String(id.to_string()));
        if let Some(parent) = parent_id {
            fields.insert("parent".to_string(), Value::String(parent.to_string()));
        }
        Value::Object(fields)
    }

    pub fn metadata(
        agent: AgentKind,
        id: &str,
        parent_id: Option<&str>,
        is_subagent: bool,
    ) -> BTreeMap<String, Value> {
        let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
        metadata.insert(Self::METADATA_KEY.to_string(), Self::object(agent, id, parent_id));
        metadata.insert("is_subagent".to_string(), Value::Bool(is_subagent));
        // Keep the previous OpenCode key so older readers still recognise Claude copies.
        if agent == AgentKind::ClaudeCode {
            metadata.insert(Self::LEGACY_CLAUDE_KEY.to_string(), Value::String(id.to_string()));
            if let Some(parent) = parent_id {
                metadata.insert(
                    Self::LEGACY_CLAUDE_PARENT_KEY.to_string(),
                    Value::String(parent.to_string()),
                );
            }
        }
        metadata
    }

    /// Reads the origin from session or message metadata. Prefers `berth_origin`, then the
    /// legacy Claude key.
    pub fn parse(metadata: &BTreeMap<String, Value>) -> Option<ParsedOrigin> {
        if let Some(origin) = metadata.get(Self::METADATA_KEY) {
            if let Some(id) = origin.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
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
            if let Some(id) = origin.as_str().filter(|s| !s.is_empty()) {
                return Some(ParsedOrigin {
                    agent: None,
                    id: id.to_string(),
                    parent_id: None,
                });
            }
        }
        if let Some(id) = metadata
            .get(Self::LEGACY_CLAUDE_KEY)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            let parent_id = metadata
                .get(Self::LEGACY_CLAUDE_PARENT_KEY)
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

    pub fn parse_json(json_text: Option<&str>) -> Option<ParsedOrigin> {
        let text = json_text?;
        let parsed: Value = serde_json::from_str(text).ok()?;
        let object = parsed.as_object()?;
        let map: BTreeMap<String, Value> = object
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Self::parse(&map)
    }
}
