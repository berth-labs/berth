use super::{AgentAdapter, CoreError, CoreResult, ProgressCallback};
use crate::environment::HostEnvironment;
use crate::migration::{
    BackupKind, DestinationAccess, DestinationCounts, DestinationWriter, OriginRecord, PreparedWrite,
    WriteReceipt, WriterInput,
};
use crate::models::*;
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const WRITER_VERSION: &str = "claude-1";
const ORIGIN_RECORD_TYPE: &str = "berth";
const ORIGIN_METADATA_KEY: &str = "berth_origin";
const LEGACY_CLAUDE_KEY: &str = "claude_code_origin";
const LEGACY_CLAUDE_PARENT_KEY: &str = "claude_code_parent";
const ORIGIN_LINE_LIMIT: usize = 8;
const MAX_ISSUES_PER_PAGE: usize = 50;

// MARK: - Adapter

pub struct ClaudeCodeAdapter {
    pub environment: HostEnvironment,
}

impl ClaudeCodeAdapter {
    pub fn new(environment: HostEnvironment) -> Self {
        Self { environment }
    }
}

impl AgentAdapter for ClaudeCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn discover(&self, environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation {
        let mut candidates: Vec<DiscoverCandidate> = Vec::new();
        if let Some(override_path) = overrides.claude_code_root.as_deref() {
            let trimmed = override_path.trim();
            if !trimmed.is_empty() {
                candidates.push(DiscoverCandidate {
                    root: environment.expand_tilde(trimmed),
                    source: LocationSource::Override,
                });
            }
        }
        if let Some(url) = environment.directory_for_variable("CLAUDE_CONFIG_DIR") {
            candidates.push(DiscoverCandidate { root: url, source: LocationSource::Environment });
        }
        if let Some(url) = environment.directory_for_variable("CLAUDE_CODE_HOME") {
            candidates.push(DiscoverCandidate { root: url, source: LocationSource::Environment });
        }
        candidates.push(DiscoverCandidate {
            root: environment.home_path(".claude"),
            source: LocationSource::DefaultLocation,
        });

        for candidate in &candidates {
            let projects = candidate.root.join("projects");
            if !is_directory(&projects) {
                continue;
            }
            match std::fs::read_dir(&projects) {
                Err(_) => {
                    let mut installation = AgentInstallation::new(AgentKind::ClaudeCode);
                    installation.root_path = Some(path_str(&candidate.root));
                    installation.store_path = Some(path_str(&projects));
                    installation.status = InstallationStatus::Unreadable { reason: "Permission denied".into() };
                    installation.detail = format!(
                        "Found {} but it cannot be read. Check file permissions.",
                        path_str(&projects)
                    );
                    installation.location_source = candidate.source;
                    return installation;
                }
                Ok(entries) => {
                    let project_count = entries
                        .filter_map(Result::ok)
                        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
                        .count();
                    let mut installation = AgentInstallation::new(AgentKind::ClaudeCode);
                    installation.root_path = Some(path_str(&candidate.root));
                    installation.store_path = Some(path_str(&projects));
                    installation.status = InstallationStatus::Available;
                    installation.detail = format!("Reading {}", path_str(&projects));
                    installation.project_count = project_count;
                    installation.location_source = candidate.source;
                    return installation;
                }
            }
        }

        let checked: Vec<String> = candidates
            .iter()
            .map(|candidate| path_str(&candidate.root.join("projects")))
            .collect();
        let first = candidates.first();
        let mut installation = AgentInstallation::new(AgentKind::ClaudeCode);
        installation.root_path = first.map(|candidate| path_str(&candidate.root));
        installation.store_path = None;
        installation.status = InstallationStatus::NotFound;
        installation.detail = format!("No projects directory found. Checked: {}", checked.join(", "));
        installation.location_source = first.map(|candidate| candidate.source).unwrap_or(LocationSource::DefaultLocation);
        installation
    }

    fn scan(
        &self,
        _environment: &HostEnvironment,
        installation: &AgentInstallation,
        previous_states: &[SourceScanState],
        progress: Option<&ProgressCallback>,
    ) -> CoreResult<ScanOutcome> {
        scan_installation(installation, previous_states, progress)
    }

    fn page(&self, session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
        page_session(session, offset, limit)
    }

    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
        let Some(path) = session.source_path.as_deref() else {
            return Ok(None);
        };
        let fp = crate::util::file_fingerprint(Path::new(path))?;
        Ok(Some(fp))
    }
}

struct DiscoverCandidate {
    root: PathBuf,
    source: LocationSource,
}

// MARK: - General file helpers

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn entry_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn is_directory(path: &Path) -> bool {
    std::fs::metadata(path).map(|meta| meta.is_dir()).unwrap_or(false)
}

/// Directory children sorted by file name, hiding dot files, resolving symlinks first.
fn directory_children(directory: &Path) -> Vec<PathBuf> {
    let resolved = std::fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
    let mut children = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&resolved) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            children.push(entry.path());
        }
    }
    children.sort_by(|left, right| entry_name(left).cmp(&entry_name(right)));
    children
}

fn file_stem_string(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

fn path_extension(path: &Path) -> Option<String> {
    path.extension().map(|ext| ext.to_string_lossy().into_owned())
}

fn distant_past() -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp(-62_135_596_800, 0).unwrap_or(DateTime::<Utc>::MIN_UTC)
}

#[derive(Debug, Clone)]
struct FileStat {
    size: i64,
    modified_at: DateTime<Utc>,
}

fn file_stat(path: &Path) -> Option<FileStat> {
    let meta = std::fs::metadata(path).ok()?;
    let size = i64::try_from(meta.len()).unwrap_or(i64::MAX);
    let modified_at = meta.modified().ok().map(DateTime::<Utc>::from).unwrap_or_else(distant_past);
    Some(FileStat { size, modified_at })
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f") {
        return Some(Utc.from_utc_datetime(&naive));
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S") {
        return Some(Utc.from_utc_datetime(&naive));
    }
    crate::util::parse_datetime(value)
}

fn preview_line(text: &str, limit: usize) -> String {
    let line = text
        .split(|ch| ch == '\n' || ch == '\r')
        .find(|segment| !segment.is_empty())
        .unwrap_or("");
    let trimmed = line.trim();
    if trimmed.chars().count() <= limit {
        trimmed.to_string()
    } else {
        let prefix: String = trimmed.chars().take(limit).collect();
        format!("{prefix}…")
    }
}

fn path_last_component(path: &str) -> String {
    if path == "/" {
        return "/".into();
    }
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn canonical_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                if let Some(child) = map.get(key) {
                    out.insert(key.clone(), canonical_json(child));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_json).collect()),
        other => other.clone(),
    }
}

fn compact_text(value: &Value) -> String {
    serde_json::to_string(&canonical_json(value)).unwrap_or_default()
}

fn obj(entries: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

// MARK: - Path decoding and identity

fn inferred_path_from_encoded(name: &str) -> String {
    if name.is_empty() {
        return "/".into();
    }
    let trimmed = name.trim_start_matches('-');
    format!("/{}", trimmed.replace('-', "/"))
}

fn encoded_name_for_path(path: &str) -> String {
    path.replace('/', "-")
}

fn destination_encoded_name(path: &str) -> String {
    let encoded = encoded_name_for_path(path);
    if encoded.is_empty() { "-".into() } else { encoded }
}

fn claude_session_id(scope: &str, original_id: &str) -> String {
    format!("claude-code:{scope}/{original_id}")
}

fn claude_subagent_id(scope: &str, parent: &str, original_id: &str) -> String {
    format!("claude-code:{scope}/{parent}/{original_id}")
}

fn migration_origin_id_from_composite(id: &str) -> String {
    if let Some(index) = id.rfind('/') {
        return id[index + 1..].to_string();
    }
    if let Some(index) = id.find(':') {
        return id[index + 1..].to_string();
    }
    id.to_string()
}

fn deterministic_uuid(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex::encode(bytes);
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn deterministic_seed(source: AgentKind, origin_id: &str, role: &str) -> String {
    format!("{}:{origin_id}:{role}", source.raw())
}

fn session_uuid(source: AgentKind, origin_id: &str) -> String {
    deterministic_uuid(&deterministic_seed(source, origin_id, "session"))
}

fn subagent_file_id(origin_id: &str) -> String {
    if origin_id.starts_with("agent-") {
        origin_id.to_string()
    } else {
        format!("agent-{origin_id}")
    }
}

// MARK: - Origin marker

fn origin_marker_object(agent: AgentKind, id: &str, parent_id: Option<&str>) -> Value {
    let mut fields = Map::new();
    fields.insert("agent".into(), Value::String(agent.raw().into()));
    fields.insert("id".into(), Value::String(id.into()));
    if let Some(parent) = parent_id {
        fields.insert("parent".into(), Value::String(parent.into()));
    }
    Value::Object(fields)
}

fn origin_marker_parse(record: &Value) -> Option<(Option<AgentKind>, String, Option<String>)> {
    if let Some(origin) = record.get(ORIGIN_METADATA_KEY) {
        if let Some(id) = origin
            .get("id")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            let agent = origin.get("agent").and_then(Value::as_str).and_then(AgentKind::from_raw);
            let parent = origin.get("parent").and_then(Value::as_str).map(str::to_string);
            return Some((agent, id.to_string(), parent));
        }
        if let Some(id) = origin.as_str().filter(|value| !value.is_empty()) {
            return Some((None, id.to_string(), None));
        }
    }
    if let Some(id) = record
        .get(LEGACY_CLAUDE_KEY)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        let parent = record.get(LEGACY_CLAUDE_PARENT_KEY).and_then(Value::as_str).map(str::to_string);
        return Some((Some(AgentKind::ClaudeCode), id.to_string(), parent));
    }
    None
}

// MARK: - Record interpretation

fn is_conversation_type(record_type: &str) -> bool {
    matches!(record_type, "user" | "assistant" | "system" | "attachment")
}

fn is_sidechain(record: &Value) -> bool {
    record.get("isSidechain").and_then(Value::as_bool) == Some(true)
        || record.get("is_sidechain").and_then(Value::as_bool) == Some(true)
}

fn group_key(record: &Value) -> Option<String> {
    if record.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    record
        .get("message")
        .and_then(|message| message.get("id"))
        .and_then(Value::as_str)
        .or_else(|| record.get("requestId").and_then(Value::as_str))
        .map(str::to_string)
}

fn tool_use_count(record: &Value) -> usize {
    let Some(blocks) = record
        .get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
    else {
        return 0;
    };
    blocks
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
        .count()
}

fn has_user_text(record: &Value) -> bool {
    let Some(content) = record.get("message").and_then(|message| message.get("content")) else {
        return false;
    };
    if let Some(text) = content.as_str() {
        return !text.is_empty();
    }
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .any(|block| block.get("type").and_then(Value::as_str) == Some("text"))
        })
        .unwrap_or(false)
}

fn text_blocks(record: &Value) -> Vec<String> {
    if record.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return Vec::new();
    }
    let Some(content) = record.get("message").and_then(|message| message.get("content")) else {
        return Vec::new();
    };
    if let Some(text) = content.as_str() {
        return vec![text.to_string()];
    }
    content
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| {
                    if block.get("type").and_then(Value::as_str) != Some("text") {
                        return None;
                    }
                    block.get("text").and_then(Value::as_str).map(str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn plain_user_text(record: &Value) -> Option<String> {
    let content = record.get("message").and_then(|message| message.get("content"))?;
    if let Some(text) = content.as_str() {
        return Some(text.to_string());
    }
    let blocks = content.as_array()?;
    let texts: Vec<String> = blocks
        .iter()
        .filter_map(|block| {
            if block.get("type").and_then(Value::as_str) != Some("text") {
                return None;
            }
            block.get("text").and_then(Value::as_str).map(str::to_string)
        })
        .collect();
    if texts.is_empty() { None } else { Some(texts.join("\n")) }
}

fn is_injected_user_text(text: &str) -> bool {
    text.contains("<local-command-caveat>")
        || text.starts_with("<local-command-stdout>")
        || text.starts_with("<local-command-stderr>")
        || text.starts_with("<local-command")
        || text.starts_with("<task-notification>")
        || text.contains("<system-reminder>")
}

fn real_user_title_text(record: &Value) -> Option<String> {
    if record.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let text = plain_user_text(record)?.trim().to_string();
    if text.is_empty() {
        return None;
    }
    if text.starts_with("<command-name>") {
        return None;
    }
    if is_injected_user_text(&text) {
        return None;
    }
    Some(text)
}

fn relocated_path(record: &Value) -> Option<String> {
    let record_type = record.get("type").and_then(Value::as_str);
    if record_type != Some("relocated") && record.get("relocatedCwd").is_none() {
        return None;
    }
    let path = record.get("relocatedCwd").and_then(Value::as_str)?.trim();
    if path.is_empty() {
        return None;
    }
    Some(path.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MalformedSample {
    kind: String,
    detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    raw_preview: Option<String>,
}

mod opt_ref_date {
    use chrono::{DateTime, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    const REFERENCE_EPOCH: i64 = 978_307_200;

    pub fn serialize<S: Serializer>(value: &Option<DateTime<Utc>>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(dt) => {
                let millis = dt.timestamp_millis() as f64;
                let seconds = millis / 1000.0 - REFERENCE_EPOCH as f64;
                serializer.serialize_f64(seconds)
            }
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error> {
        let raw = Option::<serde_json::Value>::deserialize(deserializer)?;
        Ok(match raw {
            None | Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Number(number)) => {
                number.as_f64().and_then(|value| date_from_seconds(value + REFERENCE_EPOCH as f64))
            }
            Some(serde_json::Value::String(text)) => super::parse_timestamp(&text),
            _ => None,
        })
    }

    fn date_from_seconds(seconds: f64) -> Option<DateTime<Utc>> {
        if !seconds.is_finite() {
            return None;
        }
        let millis = (seconds * 1000.0).round();
        if millis < i64::MIN as f64 || millis > i64::MAX as f64 {
            return None;
        }
        DateTime::<Utc>::from_timestamp_millis(millis as i64)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ClaudeCodeScanState {
    #[serde(skip_serializing_if = "Option::is_none")]
    cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    git_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", with = "opt_ref_date")]
    first_timestamp: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none", with = "opt_ref_date")]
    last_timestamp: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relocated_cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_user_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    message_groups: usize,
    tool_calls: usize,
    user_prompt_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_group_key: Option<String>,
    record_type_counts: BTreeMap<String, usize>,
    malformed_lines: usize,
    blank_lines: usize,
    malformed_samples: Vec<MalformedSample>,
    excerpt: String,
    excerpt_parts: usize,
}

impl Default for ClaudeCodeScanState {
    fn default() -> Self {
        Self {
            cwd: None,
            session_id: None,
            version: None,
            git_branch: None,
            first_timestamp: None,
            last_timestamp: None,
            custom_title: None,
            ai_title: None,
            relocated_cwd: None,
            agent_name: None,
            agent_type: None,
            first_user_text: None,
            model: None,
            message_groups: 0,
            tool_calls: 0,
            user_prompt_count: 0,
            last_group_key: None,
            record_type_counts: BTreeMap::new(),
            malformed_lines: 0,
            blank_lines: 0,
            malformed_samples: Vec::new(),
            excerpt: String::new(),
            excerpt_parts: 0,
        }
    }
}

impl ClaudeCodeScanState {
    const EXCERPT_PART_LIMIT: usize = 12;
    const EXCERPT_PART_CHARACTERS: usize = 1000;

    fn absorb(&mut self, record: &Value) {
        let record_type = record.get("type").and_then(Value::as_str).unwrap_or("unknown").to_string();
        *self.record_type_counts.entry(record_type.clone()).or_insert(0) += 1;

        if self.cwd.is_none() {
            if let Some(value) = record.get("cwd").and_then(Value::as_str) {
                if !value.is_empty() {
                    self.cwd = Some(value.to_string());
                }
            }
        }
        if self.session_id.is_none() {
            if let Some(value) = record.get("sessionId").and_then(Value::as_str) {
                self.session_id = Some(value.to_string());
            }
        }
        if self.version.is_none() {
            if let Some(value) = record.get("version").and_then(Value::as_str) {
                self.version = Some(value.to_string());
            }
        }
        if self.git_branch.is_none() {
            if let Some(value) = record.get("gitBranch").and_then(Value::as_str) {
                self.git_branch = Some(value.to_string());
            }
        }
        if let Some(timestamp) = record.get("timestamp").and_then(Value::as_str).and_then(parse_timestamp) {
            if self.first_timestamp.is_none() {
                self.first_timestamp = Some(timestamp.clone());
            }
            self.last_timestamp = Some(timestamp);
        }

        match record_type.as_str() {
            "custom-title" => {
                if let Some(title) = record
                    .get("customTitle")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    self.custom_title = Some(title.to_string());
                }
            }
            "ai-title" => {
                if let Some(title) = record
                    .get("aiTitle")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                {
                    self.ai_title = Some(title.to_string());
                }
            }
            "agent-name" => {
                if let Some(name) = record
                    .get("agentName")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                {
                    self.agent_name = Some(name.to_string());
                }
            }
            _ => {}
        }

        if let Some(path) = relocated_path(record) {
            self.relocated_cwd = Some(path);
        }

        if !is_conversation_type(&record_type) {
            return;
        }
        let key = group_key(record);
        if key.is_none() || key != self.last_group_key {
            self.message_groups += 1;
        }
        self.last_group_key = key;

        if record_type == "assistant" {
            self.tool_calls += tool_use_count(record);
            if self.model.is_none() {
                if let Some(model) = record
                    .get("message")
                    .and_then(|message| message.get("model"))
                    .and_then(Value::as_str)
                {
                    if model != "<synthetic>" {
                        self.model = Some(model.to_string());
                    }
                }
            }
        }
        if record_type == "user" && has_user_text(record) {
            self.user_prompt_count += 1;
        }
        if record_type == "user" && self.first_user_text.is_none() {
            if let Some(text) = real_user_title_text(record) {
                self.first_user_text = Some(text);
            }
        }
        if self.excerpt_parts < Self::EXCERPT_PART_LIMIT && (record_type == "user" || record_type == "assistant") {
            for text in text_blocks(record) {
                if self.excerpt_parts >= Self::EXCERPT_PART_LIMIT {
                    break;
                }
                let piece: String = text.chars().take(Self::EXCERPT_PART_CHARACTERS).collect();
                self.excerpt.push_str(&piece);
                self.excerpt.push('\n');
                self.excerpt_parts += 1;
            }
        }
    }

    fn note_malformed(&mut self) {
        self.malformed_lines += 1;
    }

    fn note_blank(&mut self) {
        self.blank_lines += 1;
    }

    fn resolved_title(&self) -> Option<String> {
        if let Some(custom_title) = self.custom_title.as_ref().filter(|value| !value.is_empty()) {
            return Some(custom_title.clone());
        }
        if let Some(first_user_text) = self.first_user_text.as_ref().filter(|value| !value.is_empty()) {
            return Some(preview_line(first_user_text, 120));
        }
        if let Some(ai_title) = self.ai_title.as_ref().filter(|value| !value.is_empty()) {
            return Some(ai_title.clone());
        }
        None
    }
}

fn decode_state(json: &str) -> Option<ClaudeCodeScanState> {
    serde_json::from_str::<ClaudeCodeScanState>(json).ok()
}

fn encode_state(state: &ClaudeCodeScanState) -> String {
    serde_json::to_string(state).unwrap_or_else(|_| "{}".to_string())
}

// MARK: - Scanner

#[derive(Debug, Clone)]
struct TranscriptJob {
    url: PathBuf,
    original_id: String,
    parent_original_id: Option<String>,
    agent_meta: Option<Value>,
    encoded_name: String,
    inferred_path: String,
    sidecars: Vec<String>,
}

struct JobResult {
    session: SessionSummary,
    source_state: SourceScanState,
    reused: bool,
}

struct TranscriptScan {
    state: ClaudeCodeScanState,
    source_state: SourceScanState,
    size: i64,
    modified_at: DateTime<Utc>,
    reused: bool,
}

fn discover_jobs(projects_url: &Path) -> Vec<TranscriptJob> {
    let mut jobs: Vec<TranscriptJob> = Vec::new();
    for project_directory in directory_children(projects_url) {
        let encoded_name = entry_name(&project_directory);
        let inferred_path = inferred_path_from_encoded(&encoded_name);
        let entries = directory_children(&project_directory);

        for entry in &entries {
            if path_extension(entry).as_deref() == Some("jsonl") && !is_directory(entry) {
                let original_id = file_stem_string(entry);
                if original_id == "journal" {
                    continue;
                }
                let session_directory = project_directory.join(&original_id);
                jobs.push(TranscriptJob {
                    url: entry.clone(),
                    original_id,
                    parent_original_id: None,
                    agent_meta: None,
                    encoded_name: encoded_name.clone(),
                    inferred_path: inferred_path.clone(),
                    sidecars: sidecar_names(&session_directory),
                });
            }
        }

        for entry in &entries {
            if !is_directory(entry) {
                continue;
            }
            let name = entry_name(entry);
            if name == "tool-results" || name == "memory" {
                continue;
            }
            let subagent_directory = entry.join("subagents");
            let subagent_files = directory_children(&subagent_directory)
                .into_iter()
                .filter(|file| entry_name(file).starts_with("agent-") && path_extension(file).as_deref() == Some("jsonl"));
            for file in subagent_files {
                let original_id = file_stem_string(&file);
                let meta_path = file.with_extension("meta.json");
                let agent_meta = read_json_file(&meta_path);
                jobs.push(TranscriptJob {
                    url: file,
                    original_id,
                    parent_original_id: Some(name.clone()),
                    agent_meta,
                    encoded_name: encoded_name.clone(),
                    inferred_path: inferred_path.clone(),
                    sidecars: Vec::new(),
                });
            }
        }
    }
    jobs
}

fn read_json_file(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

fn sidecar_names(session_directory: &Path) -> Vec<String> {
    directory_children(session_directory)
        .into_iter()
        .filter(|path| entry_name(path) != "subagents")
        .take(40)
        .map(|path| entry_name(&path))
        .collect()
}

fn scan_installation(
    installation: &AgentInstallation,
    previous_states: &[SourceScanState],
    progress: Option<&ProgressCallback>,
) -> CoreResult<ScanOutcome> {
    let Some(store_path) = installation.store_path.as_deref() else {
        return Ok(ScanOutcome::default());
    };
    let projects_url = Path::new(store_path);
    let mut previous: HashMap<String, &SourceScanState> = HashMap::new();
    for state in previous_states {
        previous.insert(state.source_path.clone(), state);
    }
    let jobs = discover_jobs(projects_url);
    if let Some(callback) = progress {
        callback(ScanProgress { completed: 0, total: jobs.len() });
    }

    let mut outcome = ScanOutcome::default();
    for (index, job) in jobs.iter().enumerate() {
        let path = path_str(&job.url);
        let previous_state = previous.get(&path).copied();
        let result = reduce_job(job, previous_state)?;
        outcome.sessions.push(result.session);
        outcome.source_states.push(result.source_state);
        if result.reused {
            outcome.files_reused += 1;
        } else {
            outcome.files_scanned += 1;
        }
        if let Some(callback) = progress {
            callback(ScanProgress { completed: index + 1, total: jobs.len() });
        }
    }
    outcome.sessions = attach_subagents_to_parent_projects(outcome.sessions);
    outcome.projects = projects_from(&outcome.sessions);
    Ok(outcome)
}

fn reduce_job(job: &TranscriptJob, previous: Option<&SourceScanState>) -> CoreResult<JobResult> {
    let mut transcript = reduce_transcript(&job.url, previous, job.parent_original_id.is_none())?;
    if let Some(relocated) = last_relocated_cwd(&job.url) {
        transcript.state.relocated_cwd = Some(relocated);
        transcript.source_state.state_json = encode_state(&transcript.state);
    }
    let session = make_summary(&transcript, job);
    let source_state = transcript.source_state;
    Ok(JobResult { session, source_state, reused: transcript.reused })
}

fn append_sample(samples: &mut Vec<MalformedSample>, kind: &str, line: &[u8], offset: u64) {
    if samples.len() >= 20 {
        return;
    }
    let end = line.len().min(160);
    let preview = String::from_utf8_lossy(&line[..end]).into_owned();
    samples.push(MalformedSample {
        kind: kind.to_string(),
        detail: "Record could not be decoded and was kept as an unparsed line.".into(),
        byte_offset: Some(offset),
        raw_preview: Some(preview),
    });
}

fn reduce_transcript(url: &Path, previous: Option<&SourceScanState>, skip_sidechain: bool) -> CoreResult<TranscriptScan> {
    let stat = file_stat(url).unwrap_or(FileStat { size: 0, modified_at: distant_past() });
    let original_id = file_stem_string(url);
    let session_key = SessionSummary::composite_id(AgentKind::ClaudeCode, &original_id);

    if let Some(previous) = previous {
        if previous.size == stat.size && previous.modified_at == stat.modified_at {
            if let Some(state) = decode_state(&previous.state_json) {
                return Ok(TranscriptScan {
                    state,
                    source_state: previous.clone(),
                    size: stat.size,
                    modified_at: stat.modified_at,
                    reused: true,
                });
            }
        }
    }

    let mut state = ClaudeCodeScanState::default();
    let mut start: u64 = 0;
    let head = crate::util::head_digest(url, 4096).unwrap_or_default();
    if let Some(previous) = previous {
        if previous.size <= stat.size
            && previous.head_digest == head
            && previous.offset <= stat.size.max(0) as u64
        {
            if let Some(resumed) = decode_state(&previous.state_json) {
                state = resumed;
                start = previous.offset;
            }
        }
    }

    let mut samples = state.malformed_samples.clone();
    let consumed = crate::util::read_jsonl_complete_lines(url, start, |bytes, line_start, _line_end| {
        if bytes.iter().all(|byte| *byte == 0x20 || *byte == 0x09 || *byte == 0x0D) {
            state.note_blank();
            return Ok(true);
        }
        match serde_json::from_slice::<Value>(bytes) {
            Ok(Value::Object(map)) => {
                let record = Value::Object(map);
                if skip_sidechain && is_sidechain(&record) {
                    return Ok(true);
                }
                state.absorb(&record);
            }
            Ok(_) => {
                state.note_malformed();
                append_sample(&mut samples, "non-object-record", bytes, line_start);
            }
            Err(_) => {
                state.note_malformed();
                append_sample(&mut samples, "malformed-jsonl", bytes, line_start);
            }
        }
        Ok(true)
    })?;
    state.malformed_samples = samples;

    let source_state = SourceScanState {
        source_path: path_str(url),
        session_id: session_key,
        size: stat.size,
        modified_at: stat.modified_at,
        head_digest: head,
        offset: consumed,
        state_json: encode_state(&state),
    };
    Ok(TranscriptScan {
        state,
        source_state,
        size: stat.size,
        modified_at: stat.modified_at,
        reused: false,
    })
}

fn last_relocated_cwd(url: &Path) -> Option<String> {
    let stat = file_stat(url)?;
    if stat.size <= 0 {
        return None;
    }
    let size = stat.size as u64;
    let window: u64 = 64 * 1024;
    let start = if size > window { size - window } else { 0 };
    let mut file = File::open(url).ok()?;
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).ok()?;
    if data.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&data).into_owned();
    let mut lines: Vec<&str> = text.split('\n').collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    for line in lines.iter().rev() {
        if !line.contains("relocated") {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(path) = relocated_path(&record) {
            return Some(path);
        }
    }
    None
}

fn make_summary(transcript: &TranscriptScan, job: &TranscriptJob) -> SessionSummary {
    let state = &transcript.state;
    let recorded_path = state.relocated_cwd.as_deref().or(state.cwd.as_deref());
    let project_path = recorded_path.map(str::to_string).unwrap_or_else(|| job.inferred_path.clone());
    let project_id = ProjectSummary::project_id(&project_path);
    let directory_name = path_last_component(&project_path);
    let title = state.resolved_title().unwrap_or_else(|| {
        if directory_name.is_empty() {
            if job.parent_original_id.is_none() {
                "Untitled session".into()
            } else {
                "Subagent".into()
            }
        } else {
            directory_name
        }
    });

    let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
    metadata.insert("sourceFile".into(), Value::String(transcript.source_state.source_path.clone()));
    metadata.insert("sizeBytes".into(), Value::from(transcript.size));
    metadata.insert("encodedProjectDirectory".into(), Value::String(job.encoded_name.clone()));
    metadata.insert("projectPathInferred".into(), Value::Bool(recorded_path.is_none()));
    metadata.insert("malformedLines".into(), Value::from(state.malformed_lines as u64));
    metadata.insert("blankLines".into(), Value::from(state.blank_lines as u64));
    let mut record_counts = Map::new();
    for (key, count) in &state.record_type_counts {
        record_counts.insert(key.clone(), Value::from(*count as u64));
    }
    metadata.insert("recordTypeCounts".into(), Value::Object(record_counts));
    metadata.insert("userPromptCount".into(), Value::from(state.user_prompt_count as u64));
    if let Some(version) = &state.version {
        metadata.insert("claudeCodeVersion".into(), Value::String(version.clone()));
    }
    if let Some(branch) = &state.git_branch {
        metadata.insert("gitBranch".into(), Value::String(branch.clone()));
    }
    if let Some(custom_title) = &state.custom_title {
        metadata.insert("customTitle".into(), Value::String(custom_title.clone()));
    }
    if let Some(session_id) = &state.session_id {
        metadata.insert("recordSessionId".into(), Value::String(session_id.clone()));
    }
    if !job.sidecars.is_empty() {
        metadata.insert(
            "sidecarFiles".into(),
            Value::Array(job.sidecars.iter().map(|name| Value::String(name.clone())).collect()),
        );
    }
    if !state.malformed_samples.is_empty() {
        let samples: Vec<Value> = state
            .malformed_samples
            .iter()
            .map(|sample| {
                obj(vec![
                    ("kind", Value::String(sample.kind.clone())),
                    ("byteOffset", Value::from(sample.byte_offset.unwrap_or(0))),
                    ("rawPreview", Value::String(sample.raw_preview.clone().unwrap_or_default())),
                ])
            })
            .collect();
        metadata.insert("malformedSamples".into(), Value::Array(samples));
    }
    if let Some(agent_meta) = &job.agent_meta {
        metadata.insert("agentMeta".into(), agent_meta.clone());
    }

    let fallback_date = transcript.modified_at;
    let mut summary = SessionSummary::new(
        AgentKind::ClaudeCode,
        job.original_id.clone(),
        project_id,
        project_path,
        title,
    );
    summary.parent_session_id = job
        .parent_original_id
        .as_ref()
        .map(|parent| SessionSummary::composite_id(AgentKind::ClaudeCode, parent));
    summary.is_subagent = job.parent_original_id.is_some();
    summary.subagent_type = job
        .agent_meta
        .as_ref()
        .and_then(|meta| meta.get("agentType"))
        .and_then(Value::as_str)
        .map(str::to_string);
    summary.created_at = state.first_timestamp.clone().or(Some(fallback_date));
    summary.updated_at = state.last_timestamp.clone().or(Some(fallback_date));
    summary.message_count = state.message_groups;
    summary.tool_call_count = state.tool_calls;
    summary.model = state.model.clone();
    summary.source_path = Some(transcript.source_state.source_path.clone());
    summary.metadata = metadata;
    summary.search_text = state.excerpt.clone();

    if let Some(parent_original_id) = &job.parent_original_id {
        summary.id = claude_subagent_id(&job.encoded_name, parent_original_id, &job.original_id);
        summary.parent_session_id = Some(claude_session_id(&job.encoded_name, parent_original_id));
    } else {
        summary.id = claude_session_id(&job.encoded_name, &job.original_id);
    }
    summary
}

fn attach_subagents_to_parent_projects(sessions: Vec<SessionSummary>) -> Vec<SessionSummary> {
    let mut parent_paths: HashMap<String, String> = HashMap::new();
    for session in &sessions {
        if !session.is_subagent {
            parent_paths.entry(session.id.clone()).or_insert_with(|| session.project_path.clone());
        }
    }
    sessions
        .into_iter()
        .map(|mut session| {
            if session.is_subagent {
                if let Some(parent_id) = session.parent_session_id.clone() {
                    if let Some(parent_path) = parent_paths.get(&parent_id) {
                        if parent_path != &session.project_path {
                            let working_directory = session.project_path.clone();
                            session
                                .metadata
                                .insert("agentWorkingDirectory".into(), Value::String(working_directory));
                            session.project_path = parent_path.clone();
                            session.project_id = ProjectSummary::project_id(parent_path);
                        }
                    }
                }
            }
            session
        })
        .collect()
}

fn projects_from(sessions: &[SessionSummary]) -> Vec<ProjectSummary> {
    let mut projects: BTreeMap<String, ProjectSummary> = BTreeMap::new();
    for session in sessions {
        let project = projects.entry(session.project_id.clone()).or_insert_with(|| ProjectSummary {
            id: session.project_id.clone(),
            agent: AgentKind::ClaudeCode,
            path: session.project_path.clone(),
            name: path_last_component(&session.project_path),
            session_count: 0,
            subagent_count: 0,
            last_activity_at: None,
            path_is_inferred: session
                .metadata
                .get("projectPathInferred")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            agents: vec![AgentKind::ClaudeCode],
        });
        if session.is_subagent {
            project.subagent_count += 1;
        } else {
            project.session_count += 1;
        }
        if let Some(activity) = session.updated_at {
            if project.last_activity_at.map(|current| activity > current).unwrap_or(true) {
                project.last_activity_at = Some(activity);
            }
        }
    }
    let mut out: Vec<ProjectSummary> = projects.into_values().collect();
    out.sort_by(|left, right| {
        right
            .last_activity_at
            .cmp(&left.last_activity_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    out
}

// MARK: - Parser

struct Fragment {
    group_key: Option<String>,
    role: MessageRole,
    timestamp: Option<DateTime<Utc>>,
    model: Option<String>,
    parts: Vec<ContentPart>,
    metadata: BTreeMap<String, Value>,
    uuid: Option<String>,
}

fn base_metadata(record: &Value) -> BTreeMap<String, Value> {
    let mut metadata = BTreeMap::new();
    if let Some(map) = record.as_object() {
        for (key, value) in map {
            if key != "message" {
                metadata.insert(key.clone(), value.clone());
            }
        }
    }
    metadata
}

fn flatten_tool_result(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    if let Some(text) = content.as_str() {
        return text.to_string();
    }
    let Some(blocks) = content.as_array() else {
        return compact_text(content);
    };
    blocks
        .iter()
        .map(|block| match block.get("type").and_then(Value::as_str) {
            Some("text") => block.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            Some("image") => "[image]".to_string(),
            _ => compact_text(block),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn user_parts(content: Option<&Value>) -> Vec<ContentPart> {
    let Some(content) = content else {
        return Vec::new();
    };
    if let Some(text) = content.as_str() {
        return vec![ContentPart::Text { text: text.to_string() }];
    }
    let Some(blocks) = content.as_array() else {
        return vec![ContentPart::Unknown { kind: "user-content".into(), raw: content.clone() }];
    };
    blocks
        .iter()
        .map(|block| match block.get("type").and_then(Value::as_str) {
            Some("text") => ContentPart::Text {
                text: block.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            },
            Some("tool_result") => ContentPart::ToolResult {
                result: ToolResult {
                    call_id: block.get("tool_use_id").and_then(Value::as_str).map(str::to_string),
                    output: flatten_tool_result(block.get("content")),
                    is_error: block.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    raw: Some(block.clone()),
                },
            },
            Some(kind) => ContentPart::Unknown { kind: kind.to_string(), raw: block.clone() },
            None => ContentPart::Unknown { kind: "unknown".into(), raw: block.clone() },
        })
        .collect()
}

fn assistant_parts(content: Option<&Value>) -> Vec<ContentPart> {
    let Some(content) = content else {
        return Vec::new();
    };
    if let Some(text) = content.as_str() {
        return vec![ContentPart::Text { text: text.to_string() }];
    }
    let Some(blocks) = content.as_array() else {
        return vec![ContentPart::Unknown { kind: "assistant-content".into(), raw: content.clone() }];
    };
    blocks
        .iter()
        .map(|block| match block.get("type").and_then(Value::as_str) {
            Some("text") => ContentPart::Text {
                text: block.get("text").and_then(Value::as_str).unwrap_or("").to_string(),
            },
            Some("thinking") => ContentPart::Reasoning {
                text: block.get("thinking").and_then(Value::as_str).unwrap_or("").to_string(),
            },
            Some("tool_use") => ContentPart::ToolCall {
                call: ToolCall {
                    id: block.get("id").and_then(Value::as_str).map(str::to_string),
                    name: block.get("name").and_then(Value::as_str).unwrap_or("unknown").to_string(),
                    input: block.get("input").cloned().unwrap_or_else(|| Value::Object(Map::new())),
                    status: None,
                },
            },
            Some(kind) => ContentPart::Unknown { kind: kind.to_string(), raw: block.clone() },
            None => ContentPart::Unknown { kind: "unknown".into(), raw: block.clone() },
        })
        .collect()
}

fn fragment_from_record(record: &Value) -> Option<Fragment> {
    let record_type = record.get("type").and_then(Value::as_str).unwrap_or("");
    if !is_conversation_type(record_type) {
        return None;
    }
    let mut metadata = base_metadata(record);
    let mut model: Option<String> = None;
    let mut parts: Vec<ContentPart> = Vec::new();
    let role: MessageRole;
    match record_type {
        "user" => {
            role = MessageRole::User;
            if record.get("isMeta").and_then(Value::as_bool) == Some(true) {
                metadata.insert("isMeta".into(), Value::Bool(true));
            }
            parts = user_parts(record.get("message").and_then(|message| message.get("content")));
        }
        "assistant" => {
            role = MessageRole::Assistant;
            let message = record.get("message");
            model = message
                .and_then(|value| value.get("model"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(usage) = message.and_then(|value| value.get("usage")) {
                metadata.insert("usage".into(), usage.clone());
            }
            if let Some(message_id) = message.and_then(|value| value.get("id")) {
                metadata.insert("messageId".into(), message_id.clone());
            }
            parts = assistant_parts(message.and_then(|value| value.get("content")));
        }
        "system" => {
            role = MessageRole::System;
            if let Some(subtype) = record.get("subtype") {
                metadata.insert("subtype".into(), subtype.clone());
            }
            if let Some(text) = record.get("content").and_then(Value::as_str) {
                parts.push(ContentPart::Text { text: text.to_string() });
            } else if let Some(text) = record
                .get("message")
                .and_then(|message| message.get("content"))
                .and_then(Value::as_str)
            {
                parts.push(ContentPart::Text { text: text.to_string() });
            }
            if parts.is_empty() {
                parts.push(ContentPart::Unknown { kind: "system".into(), raw: record.clone() });
            }
        }
        "attachment" => {
            role = MessageRole::System;
            let attachment = record.get("attachment").cloned().unwrap_or(Value::Null);
            let kind = attachment.get("type").and_then(Value::as_str).unwrap_or("unknown");
            parts.push(ContentPart::Unknown {
                kind: format!("attachment:{kind}"),
                raw: attachment,
            });
        }
        _ => return None,
    }
    Some(Fragment {
        group_key: group_key(record),
        role,
        timestamp: record.get("timestamp").and_then(Value::as_str).and_then(parse_timestamp),
        model,
        parts,
        metadata,
        uuid: record.get("uuid").and_then(Value::as_str).map(str::to_string),
    })
}

struct PendingMessage {
    index: i64,
    role: MessageRole,
    timestamp: Option<DateTime<Utc>>,
    model: Option<String>,
    parts: Vec<ContentPart>,
    metadata: BTreeMap<String, Value>,
    record_ids: Vec<Value>,
}

struct PageBuilder {
    session_id: String,
    window_start: i64,
    window_end: i64,
    window_end_return: usize,
    index: i64,
    open: Option<PendingMessage>,
    last_key: Option<String>,
    messages: Vec<Message>,
    issues: Vec<SourceIssue>,
    reached_end: bool,
}

impl PageBuilder {
    fn new(session_id: String, offset: usize, limit: usize) -> Self {
        let window_start = i64::try_from(offset).unwrap_or(i64::MAX);
        let end = offset.saturating_add(limit);
        let window_end = i64::try_from(end).unwrap_or(i64::MAX);
        Self {
            session_id,
            window_start,
            window_end,
            window_end_return: end,
            index: -1,
            open: None,
            last_key: None,
            messages: Vec::new(),
            issues: Vec::new(),
            reached_end: true,
        }
    }

    fn absorb(&mut self, fragment: Fragment, line_offset: u64) -> bool {
        let key = fragment.group_key.clone();
        let continues = key.is_some() && key == self.last_key && self.open.is_some();
        self.last_key = key;
        if continues {
            if let Some(mut pending) = self.open.take() {
                pending.parts.extend(fragment.parts);
                if let Some(uuid) = fragment.uuid {
                    pending.record_ids.push(Value::String(uuid));
                }
                if pending.model.is_none() {
                    pending.model = fragment.model;
                }
                self.open = Some(pending);
            }
            return false;
        }

        self.flush_open();
        self.index += 1;
        if self.index >= self.window_end {
            self.reached_end = false;
            self.open = None;
            return true;
        }
        let mut record_ids = Vec::new();
        if let Some(uuid) = fragment.uuid {
            record_ids.push(Value::String(uuid));
        }
        let mut metadata = fragment.metadata;
        metadata
            .entry("byteOffset".to_string())
            .or_insert_with(|| Value::from(line_offset));
        self.open = Some(PendingMessage {
            index: self.index,
            role: fragment.role,
            timestamp: fragment.timestamp,
            model: fragment.model,
            parts: fragment.parts,
            metadata,
            record_ids,
        });
        true
    }

    fn note_issue(&mut self, issue: SourceIssue, limit: usize) {
        let next_index = self.index.saturating_add(1);
        if self.issues.len() < limit && next_index >= self.window_start && next_index <= self.window_end {
            self.issues.push(issue);
        }
    }

    fn flush_open(&mut self) {
        let Some(pending) = self.open.take() else {
            return;
        };
        if pending.index >= self.window_start && pending.index < self.window_end {
            let mut metadata = pending.metadata;
            metadata.insert("recordIds".into(), Value::Array(pending.record_ids));
            let ordinal = usize::try_from(pending.index).unwrap_or(0);
            self.messages.push(Message {
                id: format!("{}:{}", self.session_id, pending.index),
                session_id: self.session_id.clone(),
                ordinal,
                role: pending.role,
                timestamp: pending.timestamp,
                model: pending.model,
                content_parts: pending.parts,
                metadata,
            });
        }
    }

    fn finish(&mut self) -> MessagePage {
        self.flush_open();
        let next = if self.reached_end { None } else { Some(self.window_end_return) };
        MessagePage {
            messages: std::mem::take(&mut self.messages),
            next_offset: next,
            issues: std::mem::take(&mut self.issues),
        }
    }
}

fn page_session(session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
    let Some(source_path) = session.source_path.as_deref() else {
        return Ok(MessagePage { messages: Vec::new(), next_offset: None, issues: Vec::new() });
    };
    let path = Path::new(source_path);
    if file_stat(path).is_none() {
        return Ok(MessagePage {
            messages: Vec::new(),
            next_offset: None,
            issues: vec![SourceIssue::new(
                "missing-source",
                format!("Transcript no longer exists at {source_path}."),
                None,
                None,
            )],
        });
    }

    let mut builder = PageBuilder::new(session.id.clone(), offset, limit);
    crate::util::read_jsonl_complete_lines(path, 0, |bytes, line_start, _line_end| -> io::Result<bool> {
        if bytes.iter().all(|byte| *byte == 0x20 || *byte == 0x09 || *byte == 0x0D) {
            return Ok(true);
        }
        let record = match serde_json::from_slice::<Value>(bytes) {
            Ok(value) => value,
            Err(_) => {
                let end = bytes.len().min(160);
                let preview = String::from_utf8_lossy(&bytes[..end]).into_owned();
                let issue = SourceIssue::new(
                    "malformed-jsonl",
                    "Record could not be decoded and is shown as an unparsed line.",
                    Some(line_start),
                    Some(preview),
                );
                builder.note_issue(issue, MAX_ISSUES_PER_PAGE);
                return Ok(true);
            }
        };
        if !session.is_subagent && is_sidechain(&record) {
            return Ok(true);
        }
        let Some(fragment) = fragment_from_record(&record) else {
            return Ok(true);
        };
        let starts_new_message = builder.absorb(fragment, line_start);
        if starts_new_message && builder.index >= builder.window_end {
            return Ok(false);
        }
        Ok(true)
    })?;
    Ok(builder.finish())
}

// MARK: - Conversation normalization

struct NormalizedTool {
    call_id: String,
    name: String,
    input: Value,
    output: String,
    is_error: bool,
}

struct NormalizedTurn {
    role: MessageRole,
    timestamp: Option<DateTime<Utc>>,
    model: Option<String>,
    texts: Vec<String>,
    reasoning: Vec<String>,
    tools: Vec<NormalizedTool>,
    source_ordinal: usize,
}

struct NormalizedConversation {
    turns: Vec<NormalizedTurn>,
    skipped: BTreeMap<String, usize>,
    user_prompt_count: usize,
    tool_call_count: usize,
}

fn bump_skip(skipped: &mut BTreeMap<String, usize>, reason: &str) {
    *skipped.entry(reason.to_string()).or_insert(0) += 1;
}

fn object_input(input: &Value) -> Value {
    match input {
        Value::Object(_) => input.clone(),
        Value::String(text) => obj(vec![("input", Value::String(text.clone()))]),
        other => obj(vec![("input", other.clone())]),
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

fn normalize_conversation(messages: &[Message]) -> NormalizedConversation {
    let mut turns: Vec<NormalizedTurn> = Vec::new();
    let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending: HashMap<String, (String, bool)> = HashMap::new();
    let mut user_prompts = 0usize;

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
                        ContentPart::FileReference { .. } => bump_skip(&mut skipped, "file reference"),
                        ContentPart::ToolCall { .. } | ContentPart::Reasoning { .. } => {
                            bump_skip(&mut skipped, "unexpected part in user record")
                        }
                        ContentPart::Unknown { kind, .. } => bump_skip(&mut skipped, kind),
                    }
                }
                if texts.is_empty() {
                    continue;
                }
                user_prompts += 1;
                turns.push(NormalizedTurn {
                    role: MessageRole::User,
                    timestamp: message.timestamp.clone(),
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
                            let next_index = calls.len();
                            let id = call
                                .id
                                .clone()
                                .unwrap_or_else(|| format!("call-{ordinal}-{next_index}"));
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
                        ContentPart::FileReference { .. } => bump_skip(&mut skipped, "file reference"),
                        ContentPart::Unknown { kind, .. } => bump_skip(&mut skipped, kind),
                    }
                }
                turns.push(NormalizedTurn {
                    role: MessageRole::Assistant,
                    timestamp: message.timestamp.clone(),
                    model: message.model.clone(),
                    texts,
                    reasoning,
                    tools: calls,
                    source_ordinal: ordinal,
                });
            }
            MessageRole::System | MessageRole::Tool | MessageRole::Unknown => {
                bump_skip(&mut skipped, &format!("{} message", role_raw(message.role)));
            }
        }
    }

    let mut tool_calls = 0usize;
    for turn in turns.iter_mut() {
        for tool in turn.tools.iter_mut() {
            if let Some((output, is_error)) = pending.get(&tool.call_id) {
                tool.output = output.clone();
                tool.is_error = *is_error;
            }
            tool_calls += 1;
        }
    }

    NormalizedConversation {
        turns,
        skipped,
        user_prompt_count: user_prompts,
        tool_call_count: tool_calls,
    }
}

// MARK: - Destination store

#[derive(Debug, Clone)]
struct DestinationTranscript {
    url: PathBuf,
    target_session_id: String,
    parent_target_session_id: Option<String>,
    #[allow(dead_code)]
    encoded_project: String,
    #[allow(dead_code)]
    is_subagent: bool,
}

fn destination_projects_url(home: &Path) -> PathBuf {
    home.join("projects")
}

fn main_relative_path(encoded_project: &str, session_id: &str) -> String {
    format!("projects/{encoded_project}/{session_id}.jsonl")
}

fn subagent_relative_path(encoded_project: &str, parent_id: &str, agent_id: &str) -> String {
    format!("projects/{encoded_project}/{parent_id}/subagents/{agent_id}.jsonl")
}

fn list_destination_transcripts(home: &Path) -> Vec<DestinationTranscript> {
    let projects = destination_projects_url(home);
    if !is_directory(&projects) {
        return Vec::new();
    }
    let mut files = Vec::new();
    for project_directory in directory_children(&projects) {
        if !is_directory(&project_directory) {
            continue;
        }
        let encoded = entry_name(&project_directory);
        for entry in directory_children(&project_directory) {
            if path_extension(&entry).as_deref() == Some("jsonl") && !is_directory(&entry) {
                files.push(DestinationTranscript {
                    target_session_id: file_stem_string(&entry),
                    url: entry,
                    parent_target_session_id: None,
                    encoded_project: encoded.clone(),
                    is_subagent: false,
                });
                continue;
            }
            if !is_directory(&entry) {
                continue;
            }
            let parent_id = entry_name(&entry);
            if parent_id == "tool-results" || parent_id == "memory" {
                continue;
            }
            let subagents = entry.join("subagents");
            for file in directory_children(&subagents) {
                if entry_name(&file).starts_with("agent-")
                    && path_extension(&file).as_deref() == Some("jsonl")
                    && !is_directory(&file)
                {
                    files.push(DestinationTranscript {
                        target_session_id: file_stem_string(&file),
                        url: file,
                        parent_target_session_id: Some(parent_id.clone()),
                        encoded_project: encoded.clone(),
                        is_subagent: true,
                    });
                }
            }
        }
    }
    files
}

fn read_origin_at(url: &Path) -> Option<(Option<AgentKind>, String, Option<String>, String)> {
    let mut parsed: Option<(Option<AgentKind>, String, Option<String>)> = None;
    let mut title = String::new();
    let mut lines = 0usize;
    let result = crate::util::read_jsonl_complete_lines(url, 0, |bytes, _start, _end| -> io::Result<bool> {
        lines += 1;
        let record = match serde_json::from_slice::<Value>(bytes) {
            Ok(value) => value,
            Err(_) => return Ok(lines < ORIGIN_LINE_LIMIT),
        };
        let Some(object) = record.as_object() else {
            return Ok(lines < ORIGIN_LINE_LIMIT);
        };
        if parsed.is_none()
            && (object.get("type").and_then(Value::as_str) == Some(ORIGIN_RECORD_TYPE)
                || object.contains_key(ORIGIN_METADATA_KEY))
        {
            parsed = origin_marker_parse(&record);
        }
        if title.is_empty() && object.get("type").and_then(Value::as_str) == Some("custom-title") {
            if let Some(custom) = object.get("customTitle").and_then(Value::as_str) {
                if !custom.is_empty() {
                    title = custom.to_string();
                }
            }
        }
        if title.is_empty() && object.get("type").and_then(Value::as_str) == Some("user") {
            if let Some(text) = plain_user_text(&record) {
                if !text.is_empty() {
                    title = preview_line(&text, 120);
                }
            }
        }
        Ok(lines < ORIGIN_LINE_LIMIT)
    });
    if result.is_err() {
        return None;
    }
    let parsed = parsed?;
    Some((parsed.0, parsed.1, parsed.2, title))
}

fn origin_for_transcript(file: &DestinationTranscript) -> Option<OriginRecord> {
    let parsed = read_origin_at(&file.url)?;
    Some(OriginRecord {
        target_session_id: file.target_session_id.clone(),
        origin_agent: parsed.0,
        origin_id: parsed.1,
        origin_parent_id: parsed.2,
        parent_target_session_id: file.parent_target_session_id.clone(),
        title: parsed.3,
    })
}

fn destination_counts_at(url: &Path) -> CoreResult<DestinationCounts> {
    let mut state = ClaudeCodeScanState::default();
    crate::util::read_jsonl_complete_lines(url, 0, |bytes, _start, _end| -> io::Result<bool> {
        if bytes.iter().all(|byte| *byte == 0x20 || *byte == 0x09 || *byte == 0x0D) {
            return Ok(true);
        }
        if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(bytes) {
            let record = Value::Object(map);
            state.absorb(&record);
        }
        Ok(true)
    })?;
    Ok(DestinationCounts {
        messages: state.message_groups,
        user_prompts: state.user_prompt_count,
        tool_calls: state.tool_calls,
    })
}

fn list_regular_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    collect_regular_files(root, &mut files);
    files.sort_by(|left, right| path_str(left).cmp(&path_str(right)));
    files
}

fn collect_regular_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect_regular_files(&path, files);
        } else if meta.is_file() {
            files.push(path);
        }
    }
}

fn relative_path_from_root(file: &Path, root: &Path) -> String {
    let root_text = path_str(root);
    let prefix = if root_text.ends_with('/') { root_text.clone() } else { format!("{root_text}/") };
    let file_text = path_str(file);
    if let Some(rest) = file_text.strip_prefix(&prefix) {
        rest.to_string()
    } else {
        file_name_or_empty(file)
    }
}

fn file_name_or_empty(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn double_string(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        format!("{value}")
    }
}

fn destination_state_signature(home: &Path) -> String {
    let files = list_regular_files(home);
    let lines: Vec<String> = files
        .iter()
        .map(|file| {
            let relative = relative_path_from_root(file, home);
            let stat = file_stat(file).unwrap_or(FileStat { size: 0, modified_at: distant_past() });
            let mtime: f64 = stat.modified_at.timestamp() as f64
                + (stat.modified_at.timestamp_subsec_nanos() as f64) / 1_000_000_000.0;
            format!("{relative}\t{}\t{}", stat.size, double_string(mtime))
        })
        .collect();
    crate::util::sha256_string(&lines.join("\n"))
}

fn destination_existing_project_ids(home: &Path) -> BTreeSet<String> {
    let projects = destination_projects_url(home);
    if !is_directory(&projects) {
        return BTreeSet::new();
    }
    directory_children(&projects)
        .into_iter()
        .filter(|path| is_directory(path))
        .map(|path| entry_name(&path))
        .collect()
}

fn write_new_file(data: &[u8], url: &Path) -> CoreResult<()> {
    let path = path_str(url);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644);
    }
    match options.open(url) {
        Ok(mut file) => {
            let write_result = file.write_all(data).and_then(|_| file.flush());
            if let Err(error) = write_result {
                drop(file);
                let _ = std::fs::remove_file(url);
                return Err(CoreError::Io(error));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(CoreError::msg(format!(
            "A transcript already exists at {path}. Existing files are never overwritten."
        ))),
        Err(error) => Err(CoreError::Io(error)),
    }
}

// MARK: - Transcript writer

pub struct ClaudeCodeWriter;

impl ClaudeCodeWriter {
    pub fn new() -> Self {
        Self
    }
}

#[derive(Debug, Clone)]
pub struct ClaudeCodePreparedFile {
    pub relative_path: String,
    pub jsonl: String,
    pub target_session_id: String,
}

#[derive(Debug, Clone)]
pub struct ClaudeCodeWritePayload {
    pub files: Vec<ClaudeCodePreparedFile>,
}

fn format_iso8601(date: DateTime<Utc>) -> String {
    date.with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn encode_transcript(
    session: &SessionSummary,
    conversation: &NormalizedConversation,
    session_id: &str,
    parent_origin: Option<&str>,
) -> String {
    let mut records: Vec<Value> = Vec::new();
    let origin = origin_marker_object(session.agent, &session.original_id, parent_origin);
    records.push(obj(vec![
        ("type", Value::String(ORIGIN_RECORD_TYPE.into())),
        (ORIGIN_METADATA_KEY, origin),
        ("sessionId", Value::String(session_id.into())),
        ("cwd", Value::String(session.project_path.clone())),
    ]));

    if !session.title.is_empty() {
        records.push(obj(vec![
            ("type", Value::String("custom-title".into())),
            ("customTitle", Value::String(session.title.clone())),
            ("sessionId", Value::String(session_id.into())),
        ]));
    }

    let mut previous_uuid: Option<String> = None;
    let mut record_index = 0usize;
    let cwd = session.project_path.clone();
    let is_sidechain = session.is_subagent;

    let next_uuid = |index: &mut usize| -> String {
        *index += 1;
        let role = format!("record:{}", *index);
        deterministic_uuid(&deterministic_seed(session.agent, &session.original_id, &role))
    };

    let stamp = |date: Option<DateTime<Utc>>| -> String {
        let resolved = date
            .or(session.created_at)
            .unwrap_or_else(|| DateTime::<Utc>::from_timestamp(0, 0).unwrap_or(DateTime::<Utc>::MIN_UTC));
        format_iso8601(resolved)
    };

    let base_record = |record_type: &str, uuid: String, timestamp: String, previous: &Option<String>| -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("type".into(), Value::String(record_type.to_string()));
        fields.insert("uuid".into(), Value::String(uuid.clone()));
        fields.insert("timestamp".into(), Value::String(timestamp));
        fields.insert("cwd".into(), Value::String(cwd.clone()));
        fields.insert("sessionId".into(), Value::String(session_id.to_string()));
        fields.insert("isSidechain".into(), Value::Bool(is_sidechain));
        fields.insert(
            "parentUuid".into(),
            previous.clone().map(Value::String).unwrap_or(Value::Null),
        );
        fields
    };

    for turn in &conversation.turns {
        let timestamp = stamp(turn.timestamp);
        match turn.role {
            MessageRole::User => {
                let uuid = next_uuid(&mut record_index);
                let mut record = base_record("user", uuid.clone(), timestamp, &previous_uuid);
                let content = if turn.texts.len() == 1 {
                    Value::String(turn.texts[0].clone())
                } else {
                    Value::Array(
                        turn.texts
                            .iter()
                            .map(|text| {
                                obj(vec![
                                    ("type", Value::String("text".into())),
                                    ("text", Value::String(text.clone())),
                                ])
                            })
                            .collect(),
                    )
                };
                record.insert(
                    "message".into(),
                    obj(vec![
                        ("role", Value::String("user".into())),
                        ("content", content),
                    ]),
                );
                records.push(Value::Object(record));
                previous_uuid = Some(uuid);
            }
            MessageRole::Assistant => {
                let message_seed = deterministic_seed(
                    session.agent,
                    &session.original_id,
                    &format!("message:{}", turn.source_ordinal),
                );
                let message_id = deterministic_uuid(&message_seed);
                let model = turn
                    .model
                    .clone()
                    .or_else(|| session.model.clone())
                    .unwrap_or_default();
                let mut blocks: Vec<Value> = Vec::new();
                for text in &turn.reasoning {
                    blocks.push(obj(vec![
                        ("type", Value::String("thinking".into())),
                        ("thinking", Value::String(text.clone())),
                    ]));
                }
                for text in &turn.texts {
                    blocks.push(obj(vec![
                        ("type", Value::String("text".into())),
                        ("text", Value::String(text.clone())),
                    ]));
                }
                for tool in &turn.tools {
                    blocks.push(obj(vec![
                        ("type", Value::String("tool_use".into())),
                        ("id", Value::String(tool.call_id.clone())),
                        ("name", Value::String(tool.name.clone())),
                        ("input", object_input(&tool.input)),
                    ]));
                }
                if blocks.is_empty() {
                    continue;
                }
                for block in blocks {
                    let uuid = next_uuid(&mut record_index);
                    let mut record = base_record("assistant", uuid.clone(), timestamp.clone(), &previous_uuid);
                    let mut message = Map::new();
                    message.insert("id".into(), Value::String(message_id.clone()));
                    message.insert("role".into(), Value::String("assistant".into()));
                    message.insert("content".into(), Value::Array(vec![block]));
                    if !model.is_empty() {
                        message.insert("model".into(), Value::String(model.clone()));
                    }
                    record.insert("message".into(), Value::Object(message));
                    records.push(Value::Object(record));
                    previous_uuid = Some(uuid);
                }
                if !turn.tools.is_empty() {
                    let uuid = next_uuid(&mut record_index);
                    let mut record = base_record("user", uuid.clone(), timestamp, &previous_uuid);
                    let results: Vec<Value> = turn
                        .tools
                        .iter()
                        .map(|tool| {
                            obj(vec![
                                ("type", Value::String("tool_result".into())),
                                ("tool_use_id", Value::String(tool.call_id.clone())),
                                (
                                    "content",
                                    Value::Array(vec![obj(vec![
                                        ("type", Value::String("text".into())),
                                        ("text", Value::String(tool.output.clone())),
                                    ])]),
                                ),
                                ("is_error", Value::Bool(tool.is_error)),
                            ])
                        })
                        .collect();
                    record.insert(
                        "message".into(),
                        obj(vec![
                            ("role", Value::String("user".into())),
                            ("content", Value::Array(results)),
                        ]),
                    );
                    records.push(Value::Object(record));
                    previous_uuid = Some(uuid);
                }
            }
            MessageRole::System | MessageRole::Tool | MessageRole::Unknown => {}
        }
    }

    let mut text = records
        .iter()
        .map(compact_text)
        .collect::<Vec<_>>()
        .join("\n");
    text.push('\n');
    text
}

fn ensure_directory(url: &Path, created: &mut Vec<PathBuf>) -> CoreResult<()> {
    if is_directory(url) {
        return Ok(());
    }
    if url.exists() {
        return Err(CoreError::msg(format!("{} exists and is not a directory.", path_str(url))));
    }
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut cursor = url.to_path_buf();
    while !cursor.exists() {
        if cursor.as_os_str().is_empty() {
            break;
        }
        missing.push(cursor.clone());
        match cursor.parent() {
            Some(parent) if parent != cursor.as_path() => cursor = parent.to_path_buf(),
            _ => break,
        }
    }
    std::fs::create_dir_all(url)?;
    created.extend(missing.into_iter().rev());
    Ok(())
}

impl DestinationWriter for ClaudeCodeWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn writer_version(&self) -> String {
        WRITER_VERSION.to_string()
    }

    fn prepare(
        &self,
        inputs: &[WriterInput],
        destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let _ = destination;
        let mut files: Vec<ClaudeCodePreparedFile> = Vec::new();
        let mut counts = LegacyCounts::default();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut known_projects = existing_project_ids.clone();
        let access = ClaudeCodeDestination::new();

        let mut ordered: Vec<&WriterInput> = inputs.iter().collect();
        ordered.sort_by(|left, right| {
            if left.session.is_subagent != right.session.is_subagent {
                return left.session.is_subagent.cmp(&right.session.is_subagent);
            }
            left.session.original_id.cmp(&right.session.original_id)
        });

        for input in ordered {
            let session = &input.session;
            let origin = session.original_id.clone();
            let encoded = destination_encoded_name(&session.project_path);
            let conversation = normalize_conversation(&input.messages);
            for (reason, count) in &conversation.skipped {
                *skipped.entry(reason.clone()).or_insert(0) += *count;
            }
            if !known_projects.contains(&encoded) {
                known_projects.insert(encoded.clone());
                counts.projects += 1;
            }

            let parent_origin = session
                .parent_session_id
                .as_deref()
                .map(migration_origin_id_from_composite);
            let target_id: String;
            let relative_path: String;
            let session_id_for_records: String;
            if session.is_subagent {
                let agent_id = subagent_file_id(&origin);
                let parent_id = input
                    .parent_target_id
                    .clone()
                    .or_else(|| {
                        parent_origin
                            .as_deref()
                            .map(|parent| access.target_session_id(session.agent, parent))
                    })
                    .unwrap_or_default();
                target_id = agent_id.clone();
                relative_path = subagent_relative_path(&encoded, &parent_id, &agent_id);
                session_id_for_records = parent_id;
            } else {
                let uuid = access.target_session_id(session.agent, &origin);
                target_id = uuid.clone();
                relative_path = main_relative_path(&encoded, &uuid);
                session_id_for_records = uuid;
            }
            ids.insert(origin.clone(), target_id.clone());

            let jsonl = encode_transcript(
                session,
                &conversation,
                &session_id_for_records,
                parent_origin.as_deref(),
            );
            files.push(ClaudeCodePreparedFile {
                relative_path,
                target_session_id: target_id,
                jsonl,
            });

            counts.sessions += 1;
            counts.user_messages += conversation.user_prompt_count;
            counts.tool_calls += conversation.tool_call_count;
            counts.messages += conversation.turns.len();
            counts.parts += conversation
                .turns
                .iter()
                .map(|turn| turn.texts.len() + turn.reasoning.len() + turn.tools.len())
                .sum::<usize>();
        }

        Ok(PreparedWrite {
            counts,
            skipped,
            target_id_by_origin: ids,
            payload: Box::new(ClaudeCodeWritePayload { files }),
        })
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let Some(payload) = prepared.payload.downcast_ref::<ClaudeCodeWritePayload>() else {
            return Err(CoreError::msg("The Claude Code payload was missing."));
        };
        if !is_directory(destination) {
            return Err(CoreError::msg(format!(
                "The destination store was not found at {}.",
                path_str(destination)
            )));
        }

        let mut created_files: Vec<PathBuf> = Vec::new();
        let mut created_directories: Vec<PathBuf> = Vec::new();
        let result: CoreResult<()> = (|| {
            ensure_directory(&destination_projects_url(destination), &mut created_directories)?;
            for file in &payload.files {
                if file.relative_path.contains("//") || file.relative_path.ends_with('/') {
                    return Err(CoreError::msg("A subagent transcript is missing its parent session id."));
                }
                let url = destination.join(&file.relative_path);
                if let Some(parent) = url.parent() {
                    ensure_directory(parent, &mut created_directories)?;
                }
                if url.exists() {
                    return Err(CoreError::msg(format!(
                        "A transcript already exists at {}. Existing files are never overwritten.",
                        path_str(&url)
                    )));
                }
                write_new_file(file.jsonl.as_bytes(), &url)?;
                created_files.push(url);
            }
            Ok(())
        })();

        if let Err(error) = result {
            for url in created_files.iter().rev() {
                let _ = std::fs::remove_file(url);
            }
            for url in created_directories.iter().rev() {
                let _ = std::fs::remove_dir_all(url);
            }
            return Err(error);
        }
        Ok(WriteReceipt { created_paths: created_files.iter().map(|path| path_str(path)).collect() })
    }
}

// MARK: - Destination access

pub struct ClaudeCodeDestination;

impl ClaudeCodeDestination {
    pub fn new() -> Self {
        Self
    }
}

impl DestinationAccess for ClaudeCodeDestination {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        let path = path_str(destination);
        if !destination.exists() {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!("No Claude Code home at {path}."),
                writer_version: WRITER_VERSION.to_string(),
            });
        }
        if !is_directory(destination) {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!("{path} is not a directory."),
                writer_version: WRITER_VERSION.to_string(),
            });
        }
        Ok(WriterStatus {
            is_ready: true,
            detail: format!("Claude Code home is ready at {path}."),
            writer_version: WRITER_VERSION.to_string(),
        })
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        Ok(list_destination_transcripts(destination)
            .iter()
            .filter_map(origin_for_transcript)
            .collect())
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        Ok(destination_state_signature(destination))
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        Ok(list_destination_transcripts(destination)
            .into_iter()
            .map(|file| file.target_session_id)
            .collect())
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts> {
        let Some(file) = list_destination_transcripts(destination)
            .into_iter()
            .find(|file| file.target_session_id == session_id)
        else {
            return Ok(DestinationCounts::default());
        };
        destination_counts_at(&file.url)
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        if !is_directory(destination) {
            return Ok("missing".into());
        }
        if std::fs::read_dir(destination).is_err() {
            return Ok("unreadable".into());
        }
        Ok("ok".into())
    }

    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        Ok(destination_existing_project_ids(destination))
    }

    fn backup_kind(&self, destination: &Path) -> BackupKind {
        BackupKind::Files { root: destination.to_path_buf(), index_files: Vec::new() }
    }

    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String {
        session_uuid(source, origin_id)
    }
}
