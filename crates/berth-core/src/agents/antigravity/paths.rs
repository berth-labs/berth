use super::summaries;
use crate::environment::HostEnvironment;
use crate::models::{AgentInstallation, LocationSource, PathOverrides};
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(crate) const PRODUCT_DIRECTORY_NAMES: [&str; 4] = [
    "antigravity-cli",
    "antigravity",
    "antigravity-ide",
    "antigravity-acp",
];

pub(crate) const SUMMARIES_DATABASE_NAME: &str = "conversation_summaries.db";
pub(crate) const CONVERSATIONS_DIRECTORY_NAME: &str = "conversations";
pub(crate) const BRAIN_DIRECTORY_NAME: &str = "brain";
pub(crate) const TRANSCRIPT_FILE_NAME: &str = "transcript_full.jsonl";
pub(crate) const SIDE_QUESTION_TRAJECTORY_TYPE: i64 = 22;

#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub(crate) url: PathBuf,
    pub(crate) source: LocationSource,
}

fn file_name_string(path: &Path) -> Option<String> {
    path.file_name().map(|name| name.to_string_lossy().to_string())
}

pub(crate) fn gemini_home(environment: &HostEnvironment) -> PathBuf {
    if let Some(url) = environment.directory_for_variable("GEMINI_HOME") {
        return url;
    }
    environment.home_directory.join(".gemini")
}

pub(crate) fn candidates(environment: &HostEnvironment, overrides: &PathOverrides) -> Vec<Candidate> {
    let mut result = Vec::new();
    if let Some(override_path) = overrides
        .antigravity_conversations
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        result.push(Candidate {
            url: environment.expand_tilde(override_path),
            source: LocationSource::Override,
        });
    }
    if environment.directory_for_variable("GEMINI_HOME").is_some() {
        let base = gemini_home(environment);
        for name in PRODUCT_DIRECTORY_NAMES {
            result.push(Candidate { url: base.join(name), source: LocationSource::Environment });
        }
    } else {
        let base = environment.home_directory.join(".gemini");
        for name in PRODUCT_DIRECTORY_NAMES {
            result.push(Candidate { url: base.join(name), source: LocationSource::DefaultLocation });
        }
    }
    result
}

/// Product root for a discovered path. A `conversations` directory resolves to its parent.
pub(crate) fn product_root(from: &Path) -> PathBuf {
    if file_name_string(from).as_deref() == Some(CONVERSATIONS_DIRECTORY_NAME) {
        if let Some(parent) = from.parent() {
            if !parent.as_os_str().is_empty() {
                return parent.to_path_buf();
            }
        }
    }
    from.to_path_buf()
}

pub(crate) fn conversations_directory(in_path: &Path) -> PathBuf {
    if file_name_string(in_path).as_deref() == Some(CONVERSATIONS_DIRECTORY_NAME) {
        return in_path.to_path_buf();
    }
    in_path.join(CONVERSATIONS_DIRECTORY_NAME)
}

pub(crate) fn summaries_database(in_root: &Path) -> PathBuf {
    product_root(in_root).join(SUMMARIES_DATABASE_NAME)
}

pub(crate) fn transcript(in_root: &Path, conversation_id: &str) -> PathBuf {
    product_root(in_root)
        .join(BRAIN_DIRECTORY_NAME)
        .join(conversation_id)
        .join(".system_generated")
        .join("logs")
        .join(TRANSCRIPT_FILE_NAME)
}

pub(crate) fn conversation_database(in_root: &Path, conversation_id: &str) -> PathBuf {
    let nested = conversations_directory(in_root).join(format!("{}.db", conversation_id));
    if nested.exists() {
        return nested;
    }
    let direct = product_root(in_root).join(format!("{}.db", conversation_id));
    if direct.exists() {
        return direct;
    }
    nested
}

pub(crate) fn is_readable_directory(url: &Path) -> bool {
    match std::fs::metadata(url) {
        Ok(meta) if meta.is_dir() => std::fs::read_dir(url).is_ok(),
        _ => false,
    }
}

pub(crate) fn directory_exists(url: &Path) -> bool {
    std::fs::metadata(url).map(|meta| meta.is_dir()).unwrap_or(false)
}

/// Roots the scanner should read for one installation. An override stays on that location;
/// default discovery unions every product root that exists beside the chosen one.
pub(crate) fn scan_roots(installation: &AgentInstallation) -> Vec<PathBuf> {
    if installation.location_source == LocationSource::Override {
        if let Some(store_path) = installation.store_path.as_deref().filter(|s| !s.is_empty()) {
            return vec![product_root(Path::new(store_path))];
        }
        if let Some(root_path) = installation.root_path.as_deref().filter(|s| !s.is_empty()) {
            return vec![product_root(Path::new(root_path))];
        }
        return Vec::new();
    }

    let anchor = if let Some(root_path) = installation.root_path.as_deref().filter(|s| !s.is_empty()) {
        PathBuf::from(root_path)
    } else if let Some(store_path) = installation.store_path.as_deref().filter(|s| !s.is_empty()) {
        product_root(Path::new(store_path))
    } else {
        return Vec::new();
    };

    let anchor_name = file_name_string(&anchor);
    let is_product = anchor_name
        .as_deref()
        .map(|name| PRODUCT_DIRECTORY_NAMES.contains(&name))
        .unwrap_or(false);
    let gemini = if is_product {
        anchor
            .parent()
            .map(Path::to_path_buf)
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| anchor.clone())
    } else {
        anchor.clone()
    };

    let mut roots = Vec::new();
    for name in PRODUCT_DIRECTORY_NAMES {
        let url = gemini.join(name);
        if directory_exists(&url) {
            roots.push(url);
        }
    }
    if roots.is_empty() && directory_exists(&anchor) {
        roots.push(product_root(&anchor));
    }
    roots
}

pub(crate) fn database_files(in_directory: &Path) -> Vec<PathBuf> {
    let conversations = conversations_directory(in_directory);
    let search = if directory_exists(&conversations) { conversations } else { in_directory.to_path_buf() };
    let resolved = std::fs::canonicalize(&search).unwrap_or(search);
    let Ok(entries) = std::fs::read_dir(&resolved) else { return Vec::new() };
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = file_name_string(&path) else { continue };
        if name.starts_with('.') {
            continue;
        }
        if name == SUMMARIES_DATABASE_NAME {
            continue;
        }
        let is_db = path
            .extension()
            .and_then(OsStr::to_str)
            .map(|ext| ext.eq_ignore_ascii_case("db"))
            .unwrap_or(false);
        if is_db {
            files.push(path);
        }
    }
    files.sort_by(|left, right| {
        file_name_string(left).unwrap_or_default().cmp(&file_name_string(right).unwrap_or_default())
    });
    files
}

pub(crate) fn brain_conversation_ids(in_root: &Path) -> Vec<String> {
    let brain = product_root(in_root).join(BRAIN_DIRECTORY_NAME);
    let resolved = std::fs::canonicalize(&brain).unwrap_or(brain);
    let Ok(entries) = std::fs::read_dir(&resolved) else { return Vec::new() };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = file_name_string(&path) else { continue };
        if name.starts_with('.') {
            continue;
        }
        let is_dir = std::fs::metadata(&path).map(|meta| meta.is_dir()).unwrap_or(false);
        if !is_dir || name.is_empty() {
            continue;
        }
        ids.push(name);
    }
    ids.sort();
    ids
}

#[allow(dead_code)]
pub(crate) fn conversation_ids(in_root: &Path) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = database_files(in_root)
        .iter()
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().to_string()))
        .collect();
    for id in brain_conversation_ids(in_root) {
        if transcript(in_root, &id).exists() {
            ids.insert(id);
        }
    }
    if let Ok(rows) = summaries::rows(in_root) {
        for row in rows {
            ids.insert(row.conversation_id);
        }
    }
    ids
}

pub(crate) fn created_paths(for_database: &Path) -> Vec<String> {
    let path = for_database.to_string_lossy().to_string();
    let mut paths = vec![path.clone()];
    for suffix in ["-wal", "-shm"] {
        let sidecar = format!("{}{}", path, suffix);
        if Path::new(&sidecar).exists() {
            paths.push(sidecar);
        }
    }
    paths
}

pub(crate) fn workspace_path(from_uris: Option<&str>) -> String {
    let Some(text) = from_uris else { return "/".to_string() };
    if text.trim().is_empty() {
        return "/".to_string();
    }
    if let Ok(json) = serde_json::from_str::<Value>(text) {
        if let Some(array) = json.as_array() {
            for item in array {
                if let Some(uri) = item.as_str() {
                    if let Some(path) = filesystem_path(uri) {
                        return path;
                    }
                }
            }
        } else if let Some(uri) = json.as_str() {
            if let Some(path) = filesystem_path(uri) {
                return path;
            }
        }
    }
    filesystem_path(text).unwrap_or_else(|| "/".to_string())
}

pub(crate) fn filesystem_path(uri: &str) -> Option<String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("file:") {
        let rest = &trimmed["file:".len()..];
        let raw_path = if let Some(after_slashes) = rest.strip_prefix("//") {
            if let Some(index) = after_slashes.find('/') {
                &after_slashes[index..]
            } else {
                "/"
            }
        } else {
            rest
        };
        let path = percent_decode(raw_path);
        if path.is_empty() {
            return None;
        }
        return Some(path);
    }
    if trimmed.starts_with('/') {
        return Some(trimmed.to_string());
    }
    Some(trimmed.replace("file://", ""))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = hex_digit(bytes[index + 1]);
            let low = hex_digit(bytes[index + 2]);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
