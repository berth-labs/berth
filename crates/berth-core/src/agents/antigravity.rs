mod codec;
mod common;
mod paths;
pub mod protobuf_wire;
mod scanner;
mod summaries;
mod transcript;

pub use protobuf_wire::{Field as ProtobufField, ProtobufWire, Value as ProtobufValue};

use self::codec::{AntigravityCodec, AntigravityPayload, AntigravityStore, PreparedSession};
use self::common::{
    compact_text, deterministic_session_id, distant_past, epoch_seconds, file_stat,
    normalize_conversation, origin_id_from_composite_id, origin_marker_metadata, parse_origin_json,
    ParsedOrigin,
};
use super::{AgentAdapter, CoreError, CoreResult, ProgressCallback};
use crate::environment::HostEnvironment;
use crate::migration::{
    BackupKind, DestinationAccess, DestinationCounts, DestinationWriter, OriginRecord, PreparedWrite,
    WriteReceipt, WriterInput,
};
use crate::models::*;
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub struct AntigravityAdapter {
    pub environment: HostEnvironment,
}

impl AntigravityAdapter {
    pub fn new(environment: HostEnvironment) -> Self {
        Self { environment }
    }
}

impl AgentAdapter for AntigravityAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn discover(&self, environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation {
        let candidates = paths::candidates(environment, overrides);
        for candidate in &candidates {
            let root = paths::product_root(&candidate.url);
            if !paths::directory_exists(&root) {
                continue;
            }
            let root_string = root.to_string_lossy().to_string();
            if !paths::is_readable_directory(&root) {
                let mut installation = AgentInstallation::new(AgentKind::Antigravity);
                installation.root_path = Some(root_string.clone());
                installation.store_path = Some(root_string);
                installation.status = InstallationStatus::Unreadable { reason: "Permission denied".to_string() };
                installation.detail = format!(
                    "Found {} but it cannot be read. Check file permissions.",
                    root.display()
                );
                installation.location_source = candidate.source;
                return installation;
            }
            let mut installation = AgentInstallation::new(AgentKind::Antigravity);
            installation.root_path = Some(root_string.clone());
            installation.store_path = Some(root_string);
            installation.status = InstallationStatus::Available;
            installation.detail = format!("Reading {}", root.display());
            installation.location_source = candidate.source;
            let roots = if candidate.source == LocationSource::Override {
                vec![root.clone()]
            } else {
                paths::scan_roots(&installation)
            };
            let count_roots = if roots.is_empty() { vec![root] } else { roots };
            installation.session_count = scanner::unique_conversation_count(&count_roots);
            return installation;
        }

        let first = candidates.first();
        let mut installation = AgentInstallation::new(AgentKind::Antigravity);
        installation.root_path = first.map(|candidate| {
            paths::product_root(&candidate.url).to_string_lossy().to_string()
        });
        installation.store_path = None;
        installation.status = InstallationStatus::NotFound;
        installation.detail = format!(
            "No Antigravity store found. Checked: {}",
            candidates
                .iter()
                .map(|candidate| candidate.url.to_string_lossy().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        installation.location_source = first
            .map(|candidate| candidate.source)
            .unwrap_or(LocationSource::DefaultLocation);
        installation
    }

    fn scan(
        &self,
        _environment: &HostEnvironment,
        installation: &AgentInstallation,
        previous_states: &[SourceScanState],
        progress: Option<&ProgressCallback>,
    ) -> CoreResult<ScanOutcome> {
        scanner::scan(installation, previous_states, progress)
    }

    fn page(&self, session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
        let Some(source_path) = session.source_path.as_deref() else {
            return Ok(MessagePage {
                messages: Vec::new(),
                next_offset: None,
                issues: vec![SourceIssue::new(
                    "missing-source",
                    "The session is not linked to a conversation source.",
                    None,
                    None,
                )],
            });
        };
        let url = Path::new(source_path);
        if !url.exists() {
            return Ok(MessagePage {
                messages: Vec::new(),
                next_offset: None,
                issues: vec![SourceIssue::new(
                    "missing-source",
                    format!("Conversation source no longer exists at {}.", source_path),
                    None,
                    None,
                )],
            });
        }
        let (messages, issues) = if url.file_name().and_then(|name| name.to_str()) == Some(paths::TRANSCRIPT_FILE_NAME) {
            let scan = transcript::scan(url, &session.id)?;
            (scan.messages, scan.issues)
        } else {
            (AntigravityStore::messages(session)?, Vec::new())
        };
        let start = offset;
        if start >= messages.len() {
            return Ok(MessagePage { messages: Vec::new(), next_offset: None, issues });
        }
        let end = messages.len().min(start.saturating_add(limit));
        let page = messages[start..end].to_vec();
        let next_offset = if end < messages.len() { Some(end) } else { None };
        Ok(MessagePage { messages: page, next_offset, issues })
    }

    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
        let Some(path) = session.source_path.as_deref() else {
            return Ok(None);
        };
        let fingerprint = crate::util::file_fingerprint(Path::new(path))?;
        Ok(Some(fingerprint))
    }
}

pub struct AntigravityWriter;

impl AntigravityWriter {
    pub fn new() -> Self {
        Self
    }
}

impl Default for AntigravityWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl DestinationWriter for AntigravityWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn writer_version(&self) -> String {
        "antigravity-1".to_string()
    }

    fn prepare(
        &self,
        inputs: &[WriterInput],
        _destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let mut payload = AntigravityPayload::default();
        let mut counts = LegacyCounts::default();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut known_projects = existing_project_ids.clone();
        let access = AntigravityDestination::new();

        for input in inputs {
            let session = &input.session;
            let origin = session.original_id.clone();
            let target_id = access.target_session_id(session.agent, &origin);
            ids.insert(origin.clone(), target_id.clone());
            let conversation = normalize_conversation(&input.messages);
            for (reason, count) in &conversation.skipped {
                *skipped.entry(reason.clone()).or_insert(0) += *count;
            }

            let project_id = ProjectSummary::project_id(&session.project_path);
            if !known_projects.contains(&project_id) {
                known_projects.insert(project_id);
                counts.projects += 1;
            }

            let parent_origin = session
                .parent_session_id
                .as_deref()
                .map(origin_id_from_composite_id);
            let mut origin_object = origin_marker_metadata(
                session.agent,
                &origin,
                parent_origin.as_deref(),
                session.is_subagent,
            );
            if let Some(parent_target) = &input.parent_target_id {
                origin_object.insert(
                    "parent_target_session_id".to_string(),
                    JsonValue::String(parent_target.clone()),
                );
                origin_object.insert("parentTargetId".to_string(), JsonValue::String(parent_target.clone()));
            }
            let origin_json = compact_text(&JsonValue::Object(origin_object));
            let steps = AntigravityCodec::steps(&conversation, session.created_at.as_ref());
            let step_count = steps.len();
            payload.sessions.push(PreparedSession {
                target_id,
                title: session.title.clone(),
                workspace: session.project_path.clone(),
                created_at: session.created_at,
                updated_at: session.updated_at,
                origin_json,
                steps,
            });
            counts.sessions += 1;
            counts.messages += conversation.turns.len();
            counts.user_messages += conversation.user_prompt_count;
            counts.tool_calls += conversation.tool_call_count;
            counts.parts += step_count;
        }

        Ok(PreparedWrite {
            counts,
            skipped,
            target_id_by_origin: ids,
            payload: Box::new(payload),
        })
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let payload = prepared
            .payload
            .downcast_ref::<AntigravityPayload>()
            .ok_or_else(|| CoreError::msg("The Antigravity payload was missing."))?;
        let conversations = paths::conversations_directory(destination);
        let mut created_directory = false;
        if conversations.exists() {
            let is_directory = std::fs::metadata(&conversations)
                .map(|meta| meta.is_dir())
                .unwrap_or(false);
            if !is_directory {
                return Err(CoreError::msg(format!(
                    "The Antigravity destination is not a directory: {}.",
                    conversations.display()
                )));
            }
        } else {
            let parent = conversations
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let parent_is_directory = std::fs::metadata(parent)
                .map(|meta| meta.is_dir())
                .unwrap_or(false);
            if !parent_is_directory {
                return Err(CoreError::msg(format!(
                    "The Antigravity destination is missing: {}.",
                    destination.display()
                )));
            }
            std::fs::create_dir_all(&conversations)?;
            created_directory = true;
        }

        let mut created: Vec<String> = Vec::new();
        let mut result: CoreResult<()> = Ok(());
        for session in &payload.sessions {
            let url = conversations.join(format!("{}.db", session.target_id));
            if url.exists() {
                let name = url
                    .file_name()
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_default();
                result = Err(CoreError::msg(format!(
                    "A conversation database already exists at {}. Existing files are never modified.",
                    name
                )));
                break;
            }
            match AntigravityStore::write_new_database(session, &url) {
                Ok(()) => created.extend(paths::created_paths(&url)),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        if let Err(error) = result {
            for path in &created {
                let _ = std::fs::remove_file(path);
            }
            if created_directory {
                let _ = std::fs::remove_dir_all(&conversations);
            }
            return Err(error);
        }
        Ok(WriteReceipt { created_paths: created })
    }
}

pub struct AntigravityDestination;

impl AntigravityDestination {
    pub fn new() -> Self {
        Self
    }
}

impl Default for AntigravityDestination {
    fn default() -> Self {
        Self::new()
    }
}

fn target_session_id_for(source: AgentKind, origin_id: &str) -> String {
    deterministic_session_id(source, origin_id)
}

fn format_epoch_seconds(date: &chrono::DateTime<chrono::Utc>) -> String {
    let seconds = epoch_seconds(date);
    if seconds.fract() == 0.0 {
        format!("{:.1}", seconds)
    } else {
        format!("{}", seconds)
    }
}

impl DestinationAccess for AntigravityDestination {
    fn kind(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        let writer_version = "antigravity-1".to_string();
        if let Ok(meta) = std::fs::metadata(destination) {
            if meta.is_dir() {
                return Ok(WriterStatus {
                    is_ready: true,
                    detail: format!("Conversations directory is present at {}.", destination.display()),
                    writer_version,
                });
            }
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!(
                    "The Antigravity destination is not a directory: {}.",
                    destination.display()
                ),
                writer_version,
            });
        }
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let parent_is_directory = std::fs::metadata(parent)
            .map(|meta| meta.is_dir())
            .unwrap_or(false);
        if parent_is_directory {
            return Ok(WriterStatus {
                is_ready: true,
                detail: format!(
                    "Conversations directory will be created at {}.",
                    destination.display()
                ),
                writer_version,
            });
        }
        Ok(WriterStatus {
            is_ready: false,
            detail: format!("No Antigravity conversations directory at {}.", destination.display()),
            writer_version,
        })
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        let files = paths::database_files(&paths::conversations_directory(destination));
        let mut parsed_by_target: BTreeMap<String, ParsedOrigin> = BTreeMap::new();
        let mut stored_parent_target: BTreeMap<String, String> = BTreeMap::new();
        let mut titles: BTreeMap<String, String> = BTreeMap::new();
        for file in &files {
            let target_id = file
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            let Ok(snapshot) = AntigravityStore::read_snapshot(file) else { continue };
            titles.insert(target_id.clone(), snapshot.title.clone());
            let Some(origin_json) = snapshot.origin_json.as_deref() else { continue };
            let Some(parsed) = parse_origin_json(Some(origin_json)) else { continue };
            parsed_by_target.insert(target_id.clone(), parsed);
            if let Ok(JsonValue::Object(object)) = serde_json::from_str::<JsonValue>(origin_json) {
                let stored = object
                    .get("parent_target_session_id")
                    .and_then(JsonValue::as_str)
                    .or_else(|| object.get("parentTargetId").and_then(JsonValue::as_str));
                if let Some(stored) = stored {
                    if !stored.is_empty() {
                        stored_parent_target.insert(target_id.clone(), stored.to_string());
                    }
                }
            }
        }

        let mut target_by_origin: BTreeMap<String, String> = BTreeMap::new();
        for (target_id, parsed) in &parsed_by_target {
            target_by_origin
                .entry(parsed.1.clone())
                .or_insert_with(|| target_id.clone());
        }

        let mut records: Vec<OriginRecord> = Vec::new();
        for file in &files {
            let target_id = file
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            let Some(parsed) = parsed_by_target.get(&target_id) else { continue };
            let mut parent_target = stored_parent_target.get(&target_id).cloned();
            if parent_target.is_none() {
                if let Some(parent_origin) = &parsed.2 {
                    parent_target = target_by_origin.get(parent_origin).cloned();
                    if parent_target.is_none() {
                        if let Some(agent) = parsed.0 {
                            parent_target = Some(target_session_id_for(agent, parent_origin));
                        }
                    }
                }
            }
            records.push(OriginRecord {
                target_session_id: target_id.clone(),
                origin_agent: parsed.0,
                origin_id: parsed.1.clone(),
                origin_parent_id: parsed.2.clone(),
                parent_target_session_id: parent_target,
                title: titles.get(&target_id).cloned().unwrap_or_default(),
            });
        }
        Ok(records)
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        let files = paths::database_files(&paths::conversations_directory(destination));
        let pieces: Vec<String> = files
            .iter()
            .map(|url| {
                let (size, modified) = file_stat(url).unwrap_or((0, distant_past()));
                let name = url
                    .file_name()
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_default();
                format!("{}:{}:{}", name, size, format_epoch_seconds(&modified))
            })
            .collect();
        Ok(common::sha256_string(&pieces.join("|")))
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let ids = paths::database_files(&paths::conversations_directory(destination))
            .iter()
            .filter_map(|file| file.file_stem().map(|stem| stem.to_string_lossy().to_string()))
            .collect();
        Ok(ids)
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts> {
        let url = paths::conversations_directory(destination).join(format!("{}.db", session_id));
        if !url.exists() {
            return Ok(DestinationCounts::default());
        }
        let mut session = SessionSummary::new(
            AgentKind::Antigravity,
            session_id.to_string(),
            ProjectSummary::project_id("/"),
            "/".to_string(),
            session_id.to_string(),
        );
        session.source_path = Some(url.to_string_lossy().to_string());
        let messages = AntigravityStore::messages(&session)?;
        let normalized = normalize_conversation(&messages);
        Ok(DestinationCounts {
            messages: messages.len(),
            user_prompts: normalized.user_prompt_count,
            tool_calls: normalized.tool_call_count,
        })
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        for file in paths::database_files(&paths::conversations_directory(destination)) {
            let result = AntigravityStore::quick_check(&file)?;
            if result != "ok" {
                return Ok(result);
            }
        }
        Ok("ok".to_string())
    }

    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let mut ids: BTreeSet<String> = BTreeSet::new();
        for file in paths::database_files(&paths::conversations_directory(destination)) {
            let Ok(snapshot) = AntigravityStore::read_snapshot(&file) else { continue };
            ids.insert(ProjectSummary::project_id(&snapshot.workspace));
        }
        Ok(ids)
    }

    fn backup_kind(&self, destination: &Path) -> BackupKind {
        BackupKind::Files { root: destination.to_path_buf(), index_files: Vec::new() }
    }

    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String {
        target_session_id_for(source, origin_id)
    }
}
