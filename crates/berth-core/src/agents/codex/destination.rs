use super::shared::{self, Origin};
use super::{paths, records, store};
use super::WRITER_VERSION;
use crate::agents::{CoreError, CoreResult};
use crate::migration::{
    BackupKind, DestinationAccess, DestinationCounts, OriginRecord,
};
use crate::models::*;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct CodexDestination;

impl CodexDestination {
    pub fn new() -> Self {
        Self
    }
}

pub struct ScannedRollout {
    pub session_id: String,
    pub cwd: Option<String>,
    pub title: String,
    pub origin: Option<Origin>,
}

pub fn scan_rollout(url: &Path) -> Option<ScannedRollout> {
    let mut session_id = paths::session_id_from_rollout_file(url);
    let mut cwd: Option<String> = None;
    let mut title = String::new();
    let mut origin: Option<Origin> = None;
    let _ = shared::for_each_line(url, 0, |bytes, _start, _end| {
        let Ok(record) = serde_json::from_slice::<Value>(bytes) else {
            return true;
        };
        if let Some(meta) = records::session_meta(&record) {
            if let Some(id) = meta.id {
                if !id.is_empty() {
                    session_id = Some(id);
                }
            }
            if cwd.is_none() {
                cwd = meta.cwd;
            }
            if origin.is_none() {
                origin = meta.origin;
            }
        }
        if title.is_empty() {
            if let Some(text) = records::first_user_text(&record) {
                title = shared::preview_line(&text, 120);
            }
        }
        true
    });
    let session_id = session_id.filter(|value| !value.is_empty())?;
    Some(ScannedRollout { session_id, cwd, title, origin })
}

fn rollout_url_for(id: &str, home: &Path) -> Option<PathBuf> {
    if let Some(thread) = store::threads(home).get(id) {
        if !thread.rollout_path.is_empty() {
            let path = PathBuf::from(&thread.rollout_path);
            if std::fs::metadata(&path).is_ok() {
                return Some(path);
            }
        }
    }
    for url in paths::readable_rollout_files(home) {
        if let Some(scanned) = scan_rollout(&url) {
            if scanned.session_id == id {
                return Some(url);
            }
        }
        if paths::session_id_from_rollout_file(&url).as_deref() == Some(id) {
            return Some(url);
        }
    }
    None
}

impl DestinationAccess for CodexDestination {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        let path = destination.to_string_lossy().to_string();
        if let Ok(metadata) = std::fs::metadata(destination) {
            if !metadata.is_dir() {
                return Ok(WriterStatus {
                    is_ready: false,
                    detail: format!("{} exists but is not a directory.", path),
                    writer_version: WRITER_VERSION.to_string(),
                });
            }
            if std::fs::read_dir(destination).is_err() {
                return Ok(WriterStatus {
                    is_ready: false,
                    detail: format!("Codex home at {} cannot be read.", path),
                    writer_version: WRITER_VERSION.to_string(),
                });
            }
            return Ok(WriterStatus {
                is_ready: true,
                detail: format!("Codex home is ready at {}.", path),
                writer_version: WRITER_VERSION.to_string(),
            });
        }
        let parent = destination
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        let parent_is_directory = std::fs::metadata(&parent)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if parent_is_directory {
            return Ok(WriterStatus {
                is_ready: true,
                detail: format!("Codex home will be created at {}.", path),
                writer_version: WRITER_VERSION.to_string(),
            });
        }
        Ok(WriterStatus {
            is_ready: false,
            detail: format!(
                "Codex home parent directory is missing at {}.",
                parent.to_string_lossy()
            ),
            writer_version: WRITER_VERSION.to_string(),
        })
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        let mut records_vec = Vec::new();
        for url in paths::readable_rollout_files(destination) {
            let Some(scanned) = scan_rollout(&url) else {
                continue;
            };
            let Some(origin) = &scanned.origin else {
                continue;
            };
            let parent_target_session_id = origin.parent_id.as_ref().and_then(|parent_origin| {
                origin.agent.map(|agent| {
                    shared::deterministic_uuid(&shared::deterministic_seed(
                        agent,
                        parent_origin,
                        "session",
                    ))
                })
            });
            records_vec.push(OriginRecord {
                target_session_id: scanned.session_id.clone(),
                origin_agent: origin.agent,
                origin_id: origin.id.clone(),
                origin_parent_id: origin.parent_id.clone(),
                parent_target_session_id,
                title: scanned.title.clone(),
            });
        }
        Ok(records_vec)
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        let (plain, compressed) = paths::rollout_files(destination);
        let mut parts: Vec<String> = Vec::new();
        for url in plain.into_iter().chain(compressed.into_iter()) {
            let (size, modified) = match shared::file_stat(&url) {
                Some((size, modified)) => (size, shared::modified_epoch_seconds(&modified)),
                None => (0, 0.0),
            };
            parts.push(format!(
                "{}|{}|{}",
                url.to_string_lossy(),
                size,
                shared::double_text(modified)
            ));
        }
        if let Some(state) = paths::newest_state_database(destination) {
            if let Some((size, modified)) = shared::file_stat(&state) {
                let name = state
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                parts.push(format!(
                    "state|{}|{}|{}",
                    name,
                    size,
                    shared::double_text(shared::modified_epoch_seconds(&modified))
                ));
            }
        }
        let index = paths::session_index(destination);
        if let Some((size, modified)) = shared::file_stat(&index) {
            parts.push(format!(
                "index|{}|{}",
                size,
                shared::double_text(shared::modified_epoch_seconds(&modified))
            ));
        }
        Ok(crate::util::sha256_string(&parts.join("\n")))
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let mut ids = store::thread_ids(destination);
        for url in paths::readable_rollout_files(destination) {
            if let Some(scanned) = scan_rollout(&url) {
                ids.insert(scanned.session_id);
            } else if let Some(from_name) = paths::session_id_from_rollout_file(&url) {
                ids.insert(from_name);
            }
        }
        Ok(ids)
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts> {
        let Some(url) = rollout_url_for(session_id, destination) else {
            return Ok(DestinationCounts::default());
        };
        let mut messages = 0usize;
        let mut user_prompts = 0usize;
        let mut tool_calls = 0usize;
        let result = shared::for_each_line(&url, 0, |bytes, _start, _end| {
            let Ok(record) = serde_json::from_slice::<Value>(bytes) else {
                return true;
            };
            if !records::is_conversation_item(&record) {
                return true;
            }
            messages += 1;
            if records::is_tool_call(&record) {
                tool_calls += 1;
            }
            if records::first_user_text(&record).is_some() {
                user_prompts += 1;
            }
            true
        });
        if let Err(error) = result {
            if paths::is_compressed(&url) {
                return Ok(DestinationCounts::default());
            }
            return Err(CoreError::msg(error));
        }
        Ok(DestinationCounts { messages, user_prompts, tool_calls })
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        let is_directory = std::fs::metadata(destination)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
        if is_directory && std::fs::read_dir(destination).is_ok() {
            Ok("ok".to_string())
        } else {
            Ok("unreadable".to_string())
        }
    }

    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let mut ids = BTreeSet::new();
        for thread in store::threads(destination).values() {
            if !thread.cwd.is_empty() {
                ids.insert(shared::project_id(&thread.cwd));
            }
        }
        for url in paths::readable_rollout_files(destination) {
            if let Some(scanned) = scan_rollout(&url) {
                if let Some(cwd) = scanned.cwd {
                    if !cwd.is_empty() {
                        ids.insert(shared::project_id(&cwd));
                    }
                }
            }
        }
        Ok(ids)
    }

    fn backup_kind(&self, destination: &Path) -> BackupKind {
        let mut index_files = Vec::new();
        if let Some(state) = paths::newest_state_database(destination) {
            index_files.push(state);
        }
        let session_index = paths::session_index(destination);
        if session_index.exists() {
            index_files.push(session_index);
        }
        BackupKind::Files { root: destination.to_path_buf(), index_files }
    }

    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String {
        shared::deterministic_uuid(&shared::deterministic_seed(source, origin_id, "session"))
    }
}
