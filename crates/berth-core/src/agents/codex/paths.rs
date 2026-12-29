use crate::environment::HostEnvironment;
use crate::models::{LocationSource, PathOverrides};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub const SESSIONS_DIRECTORY_NAME: &str = "sessions";
pub const ARCHIVED_DIRECTORY_NAME: &str = "archived_sessions";
pub const SESSION_INDEX_NAME: &str = "session_index.jsonl";
pub const DEFAULT_STATE_DATABASE_NAME: &str = "state_5.sqlite";

#[derive(Debug, Clone)]
pub struct HomeCandidate {
    pub path: PathBuf,
    pub source: LocationSource,
}

pub fn home_candidates(
    environment: &HostEnvironment,
    overrides: &PathOverrides,
) -> Vec<HomeCandidate> {
    let mut candidates = Vec::new();
    if let Some(override_path) = overrides
        .codex_home
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        candidates.push(HomeCandidate {
            path: environment.expand_tilde(override_path),
            source: LocationSource::Override,
        });
    }
    if let Some(path) = environment.directory_for_variable("CODEX_HOME") {
        candidates.push(HomeCandidate { path, source: LocationSource::Environment });
    }
    if let Some(path) = environment.directory_for_variable("CODEX_SQLITE_HOME") {
        let already_present = candidates.iter().any(|candidate| candidate.path == path);
        if !already_present {
            candidates.push(HomeCandidate { path, source: LocationSource::Environment });
        }
    }
    candidates.push(HomeCandidate {
        path: environment.home_path(".codex"),
        source: LocationSource::DefaultLocation,
    });
    candidates
}

pub fn sessions_directory(home: &Path) -> PathBuf {
    home.join(SESSIONS_DIRECTORY_NAME)
}

pub fn archived_directory(home: &Path) -> PathBuf {
    home.join(ARCHIVED_DIRECTORY_NAME)
}

pub fn session_index(home: &Path) -> PathBuf {
    home.join(SESSION_INDEX_NAME)
}

pub fn default_state_database(home: &Path) -> PathBuf {
    home.join(DEFAULT_STATE_DATABASE_NAME)
}

pub fn has_sessions_directory(home: &Path) -> bool {
    std::fs::metadata(sessions_directory(home))
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false)
}

pub fn has_session_index(home: &Path) -> bool {
    session_index(home).exists()
}

/// Highest `state_N.sqlite` in `home`, or `None` when none exists.
pub fn newest_state_database(home: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(home).ok()?;
    let mut best: Option<(i64, String)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(middle) = name
            .strip_prefix("state_")
            .and_then(|rest| rest.strip_suffix(".sqlite"))
        else {
            continue;
        };
        let Ok(version) = middle.parse::<i64>() else {
            continue;
        };
        match &best {
            Some((current, _)) if *current >= version => {}
            _ => best = Some((version, name)),
        }
    }
    let (_, name) = best?;
    Some(home.join(name))
}

pub fn is_available_home(home: &Path) -> bool {
    let is_directory = std::fs::metadata(home)
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);
    if !is_directory {
        return false;
    }
    let has_archived = std::fs::metadata(archived_directory(home))
        .map(|metadata| metadata.is_dir())
        .unwrap_or(false);
    has_sessions_directory(home)
        || has_archived
        || newest_state_database(home).is_some()
        || has_session_index(home)
}

pub fn is_compressed(path: &Path) -> bool {
    path.file_name()
        .map(|name| name.to_string_lossy().ends_with(".jsonl.zst"))
        .unwrap_or(false)
}

/// Plain and compressed rollout files (`plain` sorted, `compressed` sorted, compressed shadowed
/// by a plain file with the same logical path removed).
pub fn rollout_files(home: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut plain = Vec::new();
    let mut compressed = Vec::new();
    for root in [sessions_directory(home), archived_directory(home)] {
        collect_rollouts(&root, &mut plain, &mut compressed);
    }
    let plain_logical: HashSet<PathBuf> = plain.iter().cloned().collect();
    compressed.retain(|path| !plain_logical.contains(&path.with_extension("")));
    plain.sort_by_key(|path| path.to_string_lossy().to_string());
    compressed.sort_by_key(|path| path.to_string_lossy().to_string());
    (plain, compressed)
}

pub fn readable_rollout_files(home: &Path) -> Vec<PathBuf> {
    let (plain, compressed) = rollout_files(home);
    let mut files = plain;
    files.extend(compressed);
    files.sort_by_key(|path| path.to_string_lossy().to_string());
    files
}

fn collect_rollouts(root: &Path, plain: &mut Vec<PathBuf>, compressed: &mut Vec<PathBuf>) {
    let resolved = match std::fs::canonicalize(root) {
        Ok(path) => path,
        Err(_) => return,
    };
    let walker = WalkDir::new(&resolved)
        .into_iter()
        .filter_entry(|entry| {
            !entry.file_name().to_string_lossy().starts_with('.')
        });
    for entry in walker.filter_map(Result::ok) {
        let is_regular = entry.file_type().is_file()
            || (entry.file_type().is_symlink() && entry.path().is_file());
        if !is_regular {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.starts_with("rollout-") && name.ends_with(".jsonl.zst") {
            compressed.push(entry.path().to_path_buf());
        } else if name.starts_with("rollout-") && name.ends_with(".jsonl") {
            plain.push(entry.path().to_path_buf());
        }
    }
}

/// Session id encoded in `rollout-<timestamp>-<session-id>.jsonl`.
pub fn session_id_from_rollout_file(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let stripped = super::shared::strip_rollout_suffix(&name);
    let rest = stripped.strip_prefix("rollout-")?;
    let chars: Vec<char> = rest.chars().collect();
    let stamp_length = 19usize;
    if chars.len() <= stamp_length + 1 {
        return if rest.is_empty() { None } else { Some(rest.to_string()) };
    }
    if chars[stamp_length] == '-' {
        let id: String = chars[stamp_length + 1..].iter().collect();
        return if id.is_empty() { None } else { Some(id) };
    }
    if let Some(index) = chars.iter().rposition(|ch| *ch == '-') {
        return Some(chars[index + 1..].iter().collect());
    }
    Some(rest.to_string())
}
