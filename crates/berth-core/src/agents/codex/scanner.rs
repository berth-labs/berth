use super::records::{CodexScanState, ConversationBuilder};
use super::shared;
use super::{paths, store};
use crate::agents::{CoreError, CoreResult, ProgressCallback};
use crate::environment::HostEnvironment;
use crate::models::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub fn discover(environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation {
    let candidates = paths::home_candidates(environment, overrides);
    for candidate in &candidates {
        let path = candidate.path.to_string_lossy().to_string();
        let is_directory = std::fs::metadata(&candidate.path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if !is_directory {
            continue;
        }
        if std::fs::read_dir(&candidate.path).is_err() {
            let mut installation = AgentInstallation::new(AgentKind::Codex);
            installation.root_path = Some(path.clone());
            installation.store_path = Some(path.clone());
            installation.status = InstallationStatus::Unreadable {
                reason: "Permission denied".to_string(),
            };
            installation.detail =
                format!("Found {} but it cannot be read. Check file permissions.", path);
            installation.location_source = candidate.source;
            return installation;
        }
        if !paths::is_available_home(&candidate.path) {
            continue;
        }
        let (plain, _compressed) = paths::rollout_files(&candidate.path);
        let thread_count = store::thread_ids(&candidate.path).len();
        let session_count = plain.len().max(thread_count);
        let mut installation = AgentInstallation::new(AgentKind::Codex);
        installation.root_path = Some(path.clone());
        installation.store_path = Some(path.clone());
        installation.status = InstallationStatus::Available;
        installation.detail = format!("Reading {}", path);
        installation.session_count = session_count;
        installation.location_source = candidate.source;
        return installation;
    }
    let checked: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.path.to_string_lossy().to_string())
        .collect();
    let mut installation = AgentInstallation::new(AgentKind::Codex);
    if let Some(first) = candidates.first() {
        installation.root_path = Some(first.path.to_string_lossy().to_string());
        installation.location_source = first.source;
    }
    installation.store_path = None;
    installation.status = InstallationStatus::NotFound;
    installation.detail = format!("No Codex home found. Checked: {}", checked.join(", "));
    installation
}

struct TranscriptScan {
    state: CodexScanState,
    source_state: SourceScanState,
    size: i64,
    modified_at: DateTime<Utc>,
    reused: bool,
}

fn decode_state(json: &str) -> Option<CodexScanState> {
    serde_json::from_str(json).ok()
}

fn encode_state(state: &CodexScanState) -> String {
    serde_json::to_string(state).unwrap_or_else(|_| "{}".to_string())
}

fn deleting_extension_file_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    match name.rfind('.') {
        Some(index) if index > 0 => name[..index].to_string(),
        _ => name,
    }
}

pub fn scan(
    installation: &AgentInstallation,
    previous_states: &[SourceScanState],
    progress: Option<&ProgressCallback>,
) -> CoreResult<ScanOutcome> {
    let Some(store_path) = installation.store_path.as_deref() else {
        return Ok(ScanOutcome::default());
    };
    let home = PathBuf::from(store_path);
    let previous: HashMap<String, SourceScanState> = previous_states
        .iter()
        .map(|state| (state.source_path.clone(), state.clone()))
        .collect();
    let (plain, compressed) = paths::rollout_files(&home);
    let threads = store::threads(&home);
    let index = store::index_entries(&home);
    let mut outcome = ScanOutcome::default();
    let mut jobs = plain;
    for compressed_path in compressed {
        match shared::decompress_file(&compressed_path) {
            Ok(_) => jobs.push(compressed_path),
            Err(error) => {
                let name = compressed_path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                outcome.issues.push(SourceIssue::new(
                    "compressed-rollout",
                    format!(
                        "Compressed rollout {} could not be decompressed: {}",
                        name, error
                    ),
                    None,
                    None,
                ));
            }
        }
    }
    jobs.sort_by_key(|path| path.to_string_lossy().to_string());
    if let Some(callback) = progress {
        callback(ScanProgress { completed: 0, total: jobs.len() });
    }
    let total = jobs.len();
    for (offset, url) in jobs.iter().enumerate() {
        let key = url.to_string_lossy().to_string();
        let reduced = reduce(url, previous.get(&key))?;
        let session = make_summary(url, &reduced, &threads, &index);
        outcome.sessions.push(session);
        outcome.source_states.push(reduced.source_state.clone());
        if reduced.reused {
            outcome.files_reused += 1;
        } else {
            outcome.files_scanned += 1;
        }
        if let Some(callback) = progress {
            callback(ScanProgress { completed: offset + 1, total });
        }
    }
    outcome.projects = projects(&outcome.sessions);
    Ok(outcome)
}

fn reduce(url: &Path, previous: Option<&SourceScanState>) -> CoreResult<TranscriptScan> {
    let (stat_size, stat_modified) =
        shared::file_stat(url).unwrap_or((0, DateTime::<Utc>::MIN_UTC));
    if let Some(previous) = previous {
        let same_modified = previous.modified_at == stat_modified
            || (previous.modified_at.timestamp_millis() == stat_modified.timestamp_millis()
                && shared::head_digest(url, 4096) == previous.head_digest);
        if previous.size == stat_size && same_modified {
            if let Some(state) = decode_state(&previous.state_json) {
                return Ok(TranscriptScan {
                    state,
                    source_state: previous.clone(),
                    size: stat_size,
                    modified_at: stat_modified,
                    reused: true,
                });
            }
        }
    }
    let mut state = CodexScanState::default();
    let mut start: u64 = 0;
    let head = shared::head_digest(url, 4096);
    if let Some(previous) = previous {
        if previous.size <= stat_size
            && previous.head_digest == head
            && previous.offset <= stat_size.max(0) as u64
        {
            if let Some(resumed) = decode_state(&previous.state_json) {
                state = resumed;
                start = previous.offset;
            }
        }
    }
    let consumed = shared::for_each_line(url, start, |bytes, _start, _end| {
        if bytes
            .iter()
            .all(|byte| matches!(*byte, b' ' | b'\t' | b'\r'))
        {
            state.note_blank();
            return true;
        }
        match serde_json::from_slice::<Value>(bytes) {
            Ok(value @ Value::Object(_)) => state.absorb(&value),
            Ok(_) => state.note_malformed(),
            Err(_) => state.note_malformed(),
        }
        true
    })
    .map_err(CoreError::msg)?;
    let original_id = state
        .session_id
        .clone()
        .or_else(|| paths::session_id_from_rollout_file(url))
        .unwrap_or_else(|| deleting_extension_file_name(url));
    let source_state = SourceScanState {
        source_path: url.to_string_lossy().to_string(),
        session_id: SessionSummary::composite_id(AgentKind::Codex, &original_id),
        size: stat_size,
        modified_at: stat_modified,
        head_digest: head,
        offset: consumed,
        state_json: encode_state(&state),
    };
    Ok(TranscriptScan {
        state,
        source_state,
        size: stat_size,
        modified_at: stat_modified,
        reused: false,
    })
}

fn make_summary(
    url: &Path,
    scan: &TranscriptScan,
    threads: &BTreeMap<String, store::ThreadRow>,
    index: &BTreeMap<String, store::IndexEntry>,
) -> SessionSummary {
    let state = &scan.state;
    let original_id = state
        .session_id
        .clone()
        .or_else(|| paths::session_id_from_rollout_file(url))
        .unwrap_or_else(|| deleting_extension_file_name(url));
    let thread = threads.get(&original_id);
    let indexed = index.get(&original_id);
    let project_path = shared::nonempty_opt(state.cwd.as_deref())
        .or_else(|| thread.and_then(|thread| shared::nonempty_str(&thread.cwd)))
        .unwrap_or_else(|| "/".to_string());
    let thread_title = thread.and_then(|thread| shared::nonempty_str(&thread.title));
    let title = thread_title
        .or_else(|| indexed.and_then(|entry| shared::nonempty_str(&entry.name)))
        .or_else(|| {
            state
                .first_user_text
                .as_deref()
                .map(|text| shared::preview_line(text, 120))
                .and_then(|preview| shared::nonempty_str(&preview))
        })
        .unwrap_or_else(|| "Untitled session".to_string());
    let fallback = scan.modified_at;
    let created = state
        .first_timestamp
        .or_else(|| thread.and_then(|thread| thread.created_at))
        .or_else(|| shared::filename_timestamp(url))
        .unwrap_or(fallback);
    let updated = state
        .last_timestamp
        .or_else(|| thread.and_then(|thread| thread.updated_at))
        .or_else(|| indexed.and_then(|entry| entry.updated_at))
        .unwrap_or(fallback);
    let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
    metadata.insert(
        "sourceFile".to_string(),
        Value::String(url.to_string_lossy().to_string()),
    );
    metadata.insert("sizeBytes".to_string(), serde_json::json!(scan.size));
    metadata.insert(
        "malformedLines".to_string(),
        serde_json::json!(state.malformed_lines),
    );
    metadata.insert(
        "blankLines".to_string(),
        serde_json::json!(state.blank_lines),
    );
    metadata.insert(
        "userPromptCount".to_string(),
        serde_json::json!(state.user_prompt_count),
    );
    if let Some(version) = state
        .cli_version
        .clone()
        .or_else(|| thread.and_then(|thread| shared::nonempty_str(&thread.cli_version)))
    {
        metadata.insert("cliVersion".to_string(), Value::String(version));
    }
    if let Some(provider) = state
        .model_provider
        .clone()
        .or_else(|| thread.and_then(|thread| shared::nonempty_str(&thread.model_provider)))
    {
        metadata.insert("modelProvider".to_string(), Value::String(provider));
    }
    if let Some(origin_id) = &state.origin_id {
        let agent = state
            .origin_agent
            .as_deref()
            .and_then(AgentKind::from_raw)
            .unwrap_or(AgentKind::Codex);
        metadata.insert(
            "berth_origin".to_string(),
            serde_json::json!({ "agent": agent.raw(), "id": origin_id }),
        );
    }
    let parent_target: Option<String> = match (
        &state.origin_parent_id,
        state.origin_agent.as_deref().and_then(AgentKind::from_raw),
    ) {
        (Some(parent_origin), Some(agent)) => Some(shared::deterministic_uuid(
            &shared::deterministic_seed(agent, parent_origin, "session"),
        )),
        _ => None,
    };
    let parent_session_id = parent_target
        .as_ref()
        .map(|target| SessionSummary::composite_id(AgentKind::Codex, target));
    let mut session = SessionSummary::new(
        AgentKind::Codex,
        original_id,
        shared::project_id(&project_path),
        project_path,
        title,
    );
    session.parent_session_id = parent_session_id;
    session.is_subagent = parent_target.is_some() || state.is_subagent;
    session.created_at = Some(created);
    session.updated_at = Some(updated);
    session.message_count = state.message_count;
    session.tool_call_count = state.tool_call_count;
    session.model = state
        .model_provider
        .clone()
        .or_else(|| thread.and_then(|thread| shared::nonempty_str(&thread.model_provider)));
    session.source_path = Some(url.to_string_lossy().to_string());
    session.metadata = metadata;
    session.search_text = state.excerpt.clone();
    session
}

fn projects(sessions: &[SessionSummary]) -> Vec<ProjectSummary> {
    let mut projects: Vec<ProjectSummary> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for session in sessions {
        if let Some(index) = by_id.get(&session.project_id).copied() {
            let project = &mut projects[index];
            project.session_count += 1;
            if let Some(activity) = session.updated_at {
                if project
                    .last_activity_at
                    .map(|current| activity > current)
                    .unwrap_or(true)
                {
                    project.last_activity_at = Some(activity);
                }
            }
        } else {
            let name = shared::detached_last_path_component(&session.project_path);
            let mut project = ProjectSummary {
                id: session.project_id.clone(),
                agent: AgentKind::Codex,
                path: session.project_path.clone(),
                name,
                session_count: 0,
                subagent_count: 0,
                last_activity_at: None,
                path_is_inferred: false,
                agents: vec![AgentKind::Codex],
            };
            project.session_count = 1;
            if let Some(activity) = session.updated_at {
                project.last_activity_at = Some(activity);
            }
            by_id.insert(session.project_id.clone(), projects.len());
            projects.push(project);
        }
    }
    projects.sort_by(|left, right| {
        let left_time = left.last_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
        let right_time = right.last_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
        right_time.cmp(&left_time)
    });
    projects
}

pub fn page(session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
    let Some(source_path) = session.source_path.as_deref() else {
        return Ok(MessagePage { messages: Vec::new(), next_offset: None, issues: Vec::new() });
    };
    let source = Path::new(source_path);
    if shared::file_stat(source).is_none() {
        return Ok(MessagePage {
            messages: Vec::new(),
            next_offset: None,
            issues: vec![SourceIssue::new(
                "missing-source",
                format!("Rollout no longer exists at {}.", source_path),
                None,
                None,
            )],
        });
    }
    if paths::is_compressed(source) {
        if let Err(error) = shared::decompress_file(source) {
            return Ok(MessagePage {
                messages: Vec::new(),
                next_offset: None,
                issues: vec![SourceIssue::new(
                    "compressed-rollout",
                    format!("Compressed rollout could not be decompressed: {}", error),
                    None,
                    None,
                )],
            });
        }
    }
    let mut messages: Vec<Message> = Vec::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    let mut index: isize = -1;
    let mut reached_end = true;
    let mut builder = ConversationBuilder::new(session.id.clone());
    let result = shared::for_each_line(source, 0, |bytes, start, _end| {
        if bytes
            .iter()
            .all(|byte| matches!(*byte, b' ' | b'\t' | b'\r'))
        {
            return true;
        }
        let record = match serde_json::from_slice::<Value>(bytes) {
            Ok(record) => record,
            Err(_) => {
                if issues.len() < 50 {
                    let preview: String =
                        String::from_utf8_lossy(&bytes[..bytes.len().min(160)]).to_string();
                    issues.push(SourceIssue::new(
                        "malformed-jsonl",
                        "Record could not be decoded and is shown as an unparsed line.",
                        Some(start),
                        Some(preview),
                    ));
                }
                return true;
            }
        };
        let produced = builder.messages(&record, (index + 1) as usize);
        if produced.is_empty() {
            return true;
        }
        for message in produced {
            index += 1;
            if index < offset as isize {
                continue;
            }
            if index as usize >= offset.saturating_add(limit) {
                reached_end = false;
                return false;
            }
            let mut stored = message;
            stored.ordinal = index as usize;
            stored.id = format!("{}:{}", session.id, index);
            stored.metadata.insert("byteOffset".to_string(), serde_json::json!(start));
            messages.push(stored);
        }
        true
    });
    if let Err(error) = result {
        return Err(CoreError::msg(error));
    }
    Ok(MessagePage {
        messages,
        next_offset: if reached_end { None } else { Some(offset + limit) },
        issues,
    })
}

pub fn fingerprint(session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
    let Some(path) = session.source_path.as_deref() else {
        return Ok(None);
    };
    Ok(Some(crate::util::file_fingerprint(Path::new(path))?))
}
