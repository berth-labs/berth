use super::mapper;
use super::util::epoch_ms_to_datetime;
use crate::models::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn storage_root_for_store_path(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let storage = if path.is_dir() {
        path.join("storage")
    } else {
        path.parent().unwrap_or_else(|| Path::new("")).join("storage")
    };
    has_session_directory(&storage).then_some(storage)
}

pub fn storage_root_containing_session_file(path: &Path) -> Option<PathBuf> {
    let mut current = path.parent()?.to_path_buf();
    loop {
        if current.as_os_str().is_empty() {
            break;
        }
        if current.file_name().map(|name| name == "session").unwrap_or(false) {
            if let Some(storage) = current.parent() {
                if has_session_directory(storage) {
                    return Some(storage.to_path_buf());
                }
            }
        }
        let Some(parent) = current.parent() else { break };
        if parent == current {
            break;
        }
        current = parent.to_path_buf();
    }
    None
}

fn has_session_directory(storage: &Path) -> bool {
    storage.join("session").is_dir()
}

pub struct JsonSessions {
    pub sessions: Vec<SessionSummary>,
    pub files_scanned: usize,
    pub issues: Vec<SourceIssue>,
}

pub fn sessions_near(store_path: &Path) -> JsonSessions {
    let Some(storage) = storage_root_for_store_path(store_path)
        .or_else(|| storage_root_containing_session_file(store_path))
    else {
        return JsonSessions { sessions: Vec::new(), files_scanned: 0, issues: Vec::new() };
    };
    sessions_at(&storage)
}

pub fn sessions_at(storage: &Path) -> JsonSessions {
    let mut sessions = Vec::new();
    let mut issues = Vec::new();
    let files = json_files(&storage.join("session"));
    for file in &files {
        match parse_session(file, storage) {
            Some(session) => sessions.push(session),
            None => {
                let name = file.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
                issues.push(SourceIssue::new(
                    "malformed-json",
                    format!("Could not read session file {name}."),
                    None,
                    None,
                ));
            }
        }
    }
    JsonSessions { sessions, files_scanned: files.len(), issues }
}

pub fn search_excerpts(storage: &Path) -> BTreeMap<String, String> {
    let mut excerpts = BTreeMap::new();
    for session in sessions_at(storage).sessions {
        let page = messages_at(storage, &session.original_id, 0, 10_000);
        let mut texts: Vec<String> = Vec::new();
        for message in page.messages {
            if message.role != MessageRole::User {
                continue;
            }
            for part in message.content_parts {
                if let ContentPart::Text { text } = part {
                    texts.push(text.chars().take(1000).collect());
                }
            }
        }
        let joined = texts.join("\n");
        if !joined.is_empty() {
            excerpts.insert(session.original_id, joined.chars().take(12_000).collect());
        }
    }
    excerpts
}

pub fn messages_near(session_id: &str, store_path: &Path, offset: usize, limit: usize) -> MessagePage {
    let Some(storage) = storage_root_for_store_path(store_path)
        .or_else(|| storage_root_containing_session_file(store_path))
    else {
        return MessagePage {
            messages: Vec::new(),
            next_offset: None,
            issues: vec![SourceIssue::new(
                "no-json-storage",
                format!("No JSON session storage was found next to {}.", store_path.display()),
                None,
                None,
            )],
        };
    };
    messages_at(&storage, session_id, offset, limit)
}

pub fn messages_at(storage: &Path, session_id: &str, offset: usize, limit: usize) -> MessagePage {
    let message_dir = storage.join("message").join(session_id);
    let mut loaded: Vec<(f64, String, Value, Vec<Value>)> = Vec::new();
    for file in json_files(&message_dir) {
        let Ok(data) = std::fs::read(&file) else { continue };
        let Ok(value) = serde_json::from_slice::<Value>(&data) else { continue };
        let Some(id) = value.get("id").and_then(Value::as_str) else { continue };
        if id.is_empty() {
            continue;
        }
        let created = value
            .get("time")
            .and_then(|time| time.get("created"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let parts = load_parts(storage, id);
        loaded.push((created, id.to_string(), value, parts));
    }
    loaded.sort_by(|lhs, rhs| {
        lhs.0
            .partial_cmp(&rhs.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| lhs.1.cmp(&rhs.1))
    });
    let start = offset.min(loaded.len());
    let mut slice: Vec<_> = loaded.into_iter().skip(start).take(limit.saturating_add(1)).collect();
    let has_more = slice.len() > limit;
    if slice.len() > limit {
        slice.truncate(limit);
    }
    let mut messages = Vec::new();
    for (position, (created, id, data, parts)) in slice.into_iter().enumerate() {
        messages.push(mapper::legacy_message(
            id,
            session_id.to_string(),
            offset + position,
            epoch_ms_to_datetime(Some(created)),
            data,
            &parts,
        ));
    }
    MessagePage {
        messages,
        next_offset: has_more.then(|| offset.saturating_add(limit)),
        issues: Vec::new(),
    }
}

fn parse_session(file: &Path, storage: &Path) -> Option<SessionSummary> {
    let data = std::fs::read(file).ok()?;
    let value: Value = serde_json::from_slice(&data).ok()?;
    let id = value.get("id").and_then(Value::as_str)?;
    if id.is_empty() {
        return None;
    }
    let directory = value.get("directory").and_then(Value::as_str).unwrap_or("");
    let project_path = if directory.is_empty() { "/".to_string() } else { directory.to_string() };
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.is_empty())
        .unwrap_or("Untitled session")
        .to_string();
    let parent_id = value
        .get("parentID")
        .and_then(Value::as_str)
        .or_else(|| value.get("parent_id").and_then(Value::as_str));
    let created = value
        .get("time")
        .and_then(|time| time.get("created"))
        .and_then(Value::as_f64);
    let updated = value
        .get("time")
        .and_then(|time| time.get("updated"))
        .and_then(Value::as_f64)
        .or(created);
    let counts = conversation_counts(storage, id);
    let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
    metadata.insert("storageKind".into(), Value::String("json".into()));
    metadata.insert("storageTable".into(), Value::String("json".into()));
    metadata.insert("sessionFile".into(), Value::String(file.to_string_lossy().to_string()));
    if let Some(project_id) = value
        .get("projectID")
        .and_then(Value::as_str)
        .or_else(|| value.get("project_id").and_then(Value::as_str))
    {
        metadata.insert("openCodeProjectId".into(), Value::String(project_id.to_string()));
    }
    if let Some(version) = value.get("version").and_then(Value::as_str) {
        metadata.insert("openCodeVersion".into(), Value::String(version.to_string()));
    }
    let is_subagent = value.get("parentID").and_then(Value::as_str).is_some()
        || value.get("parent_id").and_then(Value::as_str).is_some();
    let parent_session_id = parent_id
        .filter(|parent| !parent.is_empty())
        .map(|parent| SessionSummary::composite_id(AgentKind::OpenCode, parent));
    Some(SessionSummary {
        id: SessionSummary::composite_id(AgentKind::OpenCode, id),
        agent: AgentKind::OpenCode,
        original_id: id.to_string(),
        project_id: ProjectSummary::project_id(&project_path),
        project_path,
        parent_session_id,
        is_subagent,
        subagent_type: None,
        title,
        created_at: epoch_ms_to_datetime(created),
        updated_at: epoch_ms_to_datetime(updated),
        message_count: counts.0,
        tool_call_count: counts.1,
        model: None,
        source_path: Some(file.to_string_lossy().to_string()),
        metadata,
        search_text: String::new(),
    })
}

fn conversation_counts(storage: &Path, session_id: &str) -> (usize, usize) {
    let message_dir = storage.join("message").join(session_id);
    let mut messages = 0usize;
    let mut tools = 0usize;
    for file in json_files(&message_dir) {
        let Ok(data) = std::fs::read(&file) else { continue };
        let Ok(value) = serde_json::from_slice::<Value>(&data) else { continue };
        let Some(id) = value.get("id").and_then(Value::as_str) else { continue };
        messages += 1;
        for part in load_parts(storage, id) {
            if part.get("type").and_then(Value::as_str) == Some("tool") {
                tools += 1;
            }
        }
    }
    (messages, tools)
}

fn load_parts(storage: &Path, message_id: &str) -> Vec<Value> {
    let part_dir = storage.join("part").join(message_id);
    json_files(&part_dir)
        .into_iter()
        .filter_map(|file| {
            let data = std::fs::read(file).ok()?;
            serde_json::from_slice::<Value>(&data).ok()
        })
        .collect()
}

fn json_files(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let walker = walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.'));
    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let is_json = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase() == "json")
            .unwrap_or(false);
        if is_json {
            files.push(path.to_path_buf());
        }
    }
    files.sort_by(|lhs, rhs| lhs.to_string_lossy().cmp(&rhs.to_string_lossy()));
    files
}
