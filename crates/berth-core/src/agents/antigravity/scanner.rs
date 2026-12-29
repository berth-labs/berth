use super::codec::{AntigravityCodec, AntigravitySnapshot, AntigravityStore};
use super::common::{distant_past, file_stat, parse_origin_json, preview_line, truncated};
use super::paths;
use super::summaries::{self, AntigravitySummaryRow};
use super::transcript;
use crate::agents::{CoreResult, ProgressCallback};
use crate::models::*;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct ConversationCopy {
    original_id: String,
    root: PathBuf,
    source_url: PathBuf,
    has_transcript: bool,
    summary: Option<AntigravitySummaryRow>,
    updated_at: Option<DateTime<Utc>>,
}

struct Listing {
    copies: Vec<ConversationCopy>,
    issues: Vec<SourceIssue>,
}

pub(crate) fn scan(
    installation: &AgentInstallation,
    previous_states: &[SourceScanState],
    progress: Option<&ProgressCallback>,
) -> CoreResult<ScanOutcome> {
    let roots = paths::scan_roots(installation);
    if roots.is_empty() {
        return Ok(ScanOutcome::default());
    }

    let mut copies: BTreeMap<String, ConversationCopy> = BTreeMap::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    for root in &roots {
        match list_in(root) {
            Ok(listed) => {
                issues.extend(listed.issues);
                for copy in listed.copies {
                    match copies.remove(&copy.original_id) {
                        Some(existing) => {
                            copies.insert(copy.original_id.clone(), preferred(existing, copy));
                        }
                        None => {
                            copies.insert(copy.original_id.clone(), copy);
                        }
                    }
                }
            }
            Err(error) => {
                issues.push(SourceIssue::new(
                    "unreadable-root",
                    format!("Could not read {}: {}", root.to_string_lossy(), error),
                    None,
                    None,
                ));
            }
        }
    }

    let ordered: Vec<ConversationCopy> = copies.into_values().collect();
    let previous: BTreeMap<String, SourceScanState> = previous_states
        .iter()
        .map(|state| (state.source_path.clone(), state.clone()))
        .collect();
    let mut outcome = ScanOutcome::default();
    outcome.issues.extend(issues);
    if let Some(callback) = progress {
        callback(ScanProgress { completed: 0, total: ordered.len() });
    }

    let mut snapshots: Vec<(ConversationCopy, AntigravitySnapshot, SourceScanState)> = Vec::new();
    for (index, copy) in ordered.iter().enumerate() {
        let session_key = SessionSummary::composite_id(AgentKind::Antigravity, &copy.original_id);
        let (size, modified_at) = file_stat(&copy.source_url).unwrap_or((0, distant_past()));
        let source_path = copy.source_url.to_string_lossy().to_string();
        if let Some(prior) = previous.get(&source_path) {
            if prior.size == size && prior.modified_at == modified_at {
                if let Some(snapshot) = AntigravitySnapshot::decode(&prior.state_json) {
                    snapshots.push((copy.clone(), snapshot, prior.clone()));
                    outcome.files_reused += 1;
                    if let Some(callback) = progress {
                        callback(ScanProgress { completed: index + 1, total: ordered.len() });
                    }
                    continue;
                }
            }
        }
        match snapshot_for(copy) {
            Ok(snapshot) => {
                let head = crate::util::head_digest(&copy.source_url, 4096).unwrap_or_default();
                let state = SourceScanState {
                    source_path: source_path.clone(),
                    session_id: session_key,
                    size,
                    modified_at,
                    head_digest: head,
                    offset: if size > 0 { size as u64 } else { 0 },
                    state_json: snapshot.encode(),
                };
                snapshots.push((copy.clone(), snapshot, state));
                outcome.files_scanned += 1;
            }
            Err(error) => {
                let name = copy
                    .source_url
                    .file_name()
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_default();
                outcome.issues.push(SourceIssue::new(
                    "unreadable-source",
                    format!("Could not read {}: {}", name, error),
                    None,
                    None,
                ));
            }
        }
        if let Some(callback) = progress {
            callback(ScanProgress { completed: index + 1, total: ordered.len() });
        }
    }

    let mut origin_to_id: BTreeMap<String, String> = BTreeMap::new();
    for (_, snapshot, _) in &snapshots {
        if let Some((_, origin_id, _)) = parse_origin_json(snapshot.origin_json.as_deref()) {
            origin_to_id.entry(origin_id).or_insert_with(|| snapshot.original_id.clone());
        }
    }
    let known_ids: BTreeSet<String> = snapshots.iter().map(|(_, snapshot, _)| snapshot.original_id.clone()).collect();

    for (copy, snapshot, state) in snapshots {
        outcome.sessions.push(AntigravityCodec::summary(&snapshot, &copy.source_url, &origin_to_id, &known_ids));
        outcome.source_states.push(state);
    }
    outcome.projects = AntigravityCodec::projects(&outcome.sessions);
    Ok(outcome)
}

pub(crate) fn unique_conversation_count(roots: &[PathBuf]) -> usize {
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for root in roots {
        if let Ok(listed) = list_in(root) {
            for copy in listed.copies {
                ids.insert(copy.original_id);
            }
        }
    }
    ids.len()
}

fn list_in(root: &Path) -> CoreResult<Listing> {
    let summaries_exist = paths::summaries_database(root).exists();
    let mut summary_by_id: BTreeMap<String, AntigravitySummaryRow> = BTreeMap::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    if summaries_exist {
        match summaries::rows(root) {
            Ok(rows) => {
                for row in rows {
                    summary_by_id.insert(row.conversation_id.clone(), row);
                }
            }
            Err(error) => {
                issues.push(SourceIssue::new(
                    "unreadable-summaries",
                    format!(
                        "Could not read conversation summaries at {}: {}",
                        paths::summaries_database(root).display(),
                        error
                    ),
                    None,
                    None,
                ));
            }
        }
    }

    let mut ids: BTreeSet<String> = summary_by_id.keys().cloned().collect();
    for file in paths::database_files(root) {
        if let Some(stem) = file.file_stem() {
            ids.insert(stem.to_string_lossy().to_string());
        }
    }
    for id in paths::brain_conversation_ids(root) {
        if transcript::exists(&paths::transcript(root, &id)) {
            ids.insert(id);
        }
    }

    let mut copies: Vec<ConversationCopy> = Vec::new();
    for id in ids {
        let transcript_path = paths::transcript(root, &id);
        let database = paths::conversation_database(root, &id);
        let has_transcript = transcript::exists(&transcript_path);
        let has_database = database.exists();
        let summary = summary_by_id.get(&id).cloned();
        if !has_transcript && !has_database && summary.is_none() {
            continue;
        }
        let trajectory_type = summary
            .as_ref()
            .and_then(|row| row.trajectory_type)
            .or_else(|| if has_database { AntigravityStore::trajectory_type(&database) } else { None });
        if trajectory_type == Some(paths::SIDE_QUESTION_TRAJECTORY_TYPE) {
            continue;
        }
        if summaries_exist && summary.is_none() {
            let side_question = (has_transcript && transcript::is_side_question_at(&transcript_path))
                || (has_database && AntigravityStore::is_side_question(&database));
            if side_question {
                continue;
            }
        }
        let source_url = if has_transcript {
            transcript_path
        } else if has_database {
            database
        } else {
            continue;
        };
        let updated_at = summary
            .as_ref()
            .and_then(|row| row.last_modified)
            .or_else(|| file_stat(&source_url).map(|(_, modified)| modified));
        copies.push(ConversationCopy {
            original_id: id,
            root: root.to_path_buf(),
            source_url,
            has_transcript,
            summary,
            updated_at,
        });
    }
    Ok(Listing { copies, issues })
}

fn preferred(left: ConversationCopy, right: ConversationCopy) -> ConversationCopy {
    if left.has_transcript != right.has_transcript {
        return if left.has_transcript { left } else { right };
    }
    let left_time = left.updated_at.unwrap_or_else(distant_past);
    let right_time = right.updated_at.unwrap_or_else(distant_past);
    if right_time > left_time {
        right
    } else {
        left
    }
}

fn snapshot_for(copy: &ConversationCopy) -> CoreResult<AntigravitySnapshot> {
    if copy.has_transcript {
        return snapshot_from_transcript(copy);
    }
    let mut snapshot = AntigravityStore::read_snapshot(&copy.source_url)?;
    apply_summary(copy.summary.as_ref(), &mut snapshot);
    Ok(snapshot)
}

fn snapshot_from_transcript(copy: &ConversationCopy) -> CoreResult<AntigravitySnapshot> {
    let session_id = SessionSummary::composite_id(AgentKind::Antigravity, &copy.original_id);
    let scan = transcript::scan(&copy.source_url, &session_id)?;
    let mut title = copy.summary.as_ref().map(|row| row.title.clone()).unwrap_or_default();
    if title.is_empty() {
        title = copy.summary.as_ref().map(|row| row.preview.clone()).unwrap_or_default();
    }
    if title.is_empty() {
        title = match &scan.first_user_text {
            Some(text) => preview_line(text, 120),
            None => copy.original_id.clone(),
        };
    }
    let mut workspace = paths::workspace_path(copy.summary.as_ref().and_then(|row| row.workspace_uris.as_deref()));
    let mut origin_json: Option<String> = None;
    let mut created_at = scan.first_timestamp;
    let mut updated_at = copy
        .summary
        .as_ref()
        .and_then(|row| row.last_modified)
        .or(scan.last_timestamp)
        .or(created_at);
    let database = paths::conversation_database(&copy.root, &copy.original_id);
    if database.exists() {
        if let Ok(db_snapshot) = AntigravityStore::read_snapshot(&database) {
            origin_json = db_snapshot.origin_json.clone();
            if workspace == "/" {
                workspace = db_snapshot.workspace.clone();
            }
            if created_at.is_none() {
                created_at = db_snapshot.created_at;
            }
            if updated_at.is_none() {
                updated_at = db_snapshot.updated_at;
            }
        }
    }
    let mut snapshot = AntigravitySnapshot {
        original_id: copy.original_id.clone(),
        title,
        workspace: if workspace.is_empty() { "/".to_string() } else { workspace },
        created_at,
        updated_at,
        origin_json: origin_json.clone(),
        message_count: scan.messages.len(),
        tool_call_count: scan.tool_call_count,
        user_prompt_count: scan.user_prompt_count,
        search_text: if scan.search_text.is_empty() {
            copy.summary.as_ref().map(|row| row.preview.clone()).unwrap_or_default()
        } else {
            scan.search_text.clone()
        },
        has_meta: origin_json.is_some(),
        parent_conversation_id: copy.summary.as_ref().and_then(|row| row.parent_conversation_id.clone()),
        is_subagent: is_subagent(copy.summary.as_ref()),
        agent_name: copy.summary.as_ref().map(|row| row.agent_name.clone()),
        model: scan.model.clone(),
    };
    apply_summary(copy.summary.as_ref(), &mut snapshot);
    Ok(snapshot)
}

fn apply_summary(summary: Option<&AntigravitySummaryRow>, snapshot: &mut AntigravitySnapshot) {
    let Some(summary) = summary else { return };
    if !summary.title.is_empty() {
        snapshot.title = summary.title.clone();
    } else if snapshot.title.is_empty() && !summary.preview.is_empty() {
        snapshot.title = preview_line(&summary.preview, 120);
    }
    let workspace = paths::workspace_path(summary.workspace_uris.as_deref());
    if workspace != "/" {
        snapshot.workspace = workspace;
    }
    if let Some(modified) = summary.last_modified {
        snapshot.updated_at = Some(modified);
    }
    if snapshot.search_text.is_empty() {
        snapshot.search_text = truncated(&summary.preview, 2_000);
    }
    snapshot.parent_conversation_id = summary
        .parent_conversation_id
        .clone()
        .or_else(|| snapshot.parent_conversation_id.clone());
    snapshot.is_subagent = snapshot.is_subagent || is_subagent(Some(summary));
    if snapshot.agent_name.is_none() || snapshot.agent_name.as_deref() == Some("") {
        if !summary.agent_name.is_empty() {
            snapshot.agent_name = Some(summary.agent_name.clone());
        }
    }
}

fn is_subagent(summary: Option<&AntigravitySummaryRow>) -> bool {
    let Some(summary) = summary else { return false };
    summary.nesting_depth > 0 || !summary.agent_name.is_empty()
}
