//! Context Files service: discovery, redacted previews, and overwrite-protected
//! copies of instruction files. Source files are never mutated.

use crate::agents::{CoreError, CoreResult};
use crate::environment::HostEnvironment;
use crate::models::{AgentKind, ContextCopyResult, ContextFile, ContextKind, ContextPreview};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

fn kind_raw(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::Instructions => "instructions",
        ContextKind::Memory => "memory",
        ContextKind::Rule => "rule",
        ContextKind::Settings => "settings",
        ContextKind::Configuration => "configuration",
    }
}

fn agent_for_name(name: &str) -> Option<AgentKind> {
    match name {
        "CLAUDE.md" | "CLAUDE.local.md" | ".claude/CLAUDE.md" | "settings.json" => {
            Some(AgentKind::ClaudeCode)
        }
        "AGENTS.md" | "opencode.json" | "opencode.jsonc" => Some(AgentKind::OpenCode),
        _ => None,
    }
}

fn opencode_config_directory(environment: &HostEnvironment) -> PathBuf {
    if let Some(xdg) = environment.directory_for_variable("XDG_CONFIG_HOME") {
        return xdg.join("opencode");
    }
    environment.home_directory.join(".config/opencode")
}

fn file_size(path: &Path) -> i64 {
    fs::metadata(path)
        .map(|metadata| metadata.len() as i64)
        .unwrap_or(0)
}

fn file_modified(path: &Path) -> Option<DateTime<Utc>> {
    fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .map(DateTime::<Utc>::from)
}

fn existing_files(
    candidates: &[(PathBuf, &str, ContextKind)],
    agent: Option<AgentKind>,
    project_path: Option<&str>,
) -> Vec<ContextFile> {
    let mut files = Vec::new();
    for (path, name, kind) in candidates {
        if !path.exists() {
            continue;
        }
        files.push(ContextFile {
            path: path.to_string_lossy().to_string(),
            display_name: (*name).to_string(),
            agent: agent.or_else(|| agent_for_name(name)),
            kind: *kind,
            project_path: project_path.map(str::to_string),
            size_bytes: file_size(path),
            modified_at: file_modified(path),
        });
    }
    files
}

fn child_directories(directory: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return out;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if fs::metadata(&path)
            .map(|meta| meta.is_dir())
            .unwrap_or(false)
        {
            out.push(path);
        }
    }
    out.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    out
}

fn markdown_files(directory: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return out;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            out.push(path);
        }
    }
    out.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    out
}

/// Discovers instruction, memory, rule, settings, and configuration files without writing
/// anything. Paths are returned in the same stable order as the reference implementation.
pub fn discover(
    environment: &HostEnvironment,
    claude_code_root: Option<&Path>,
    project_paths: &[String],
) -> Vec<ContextFile> {
    let mut files: Vec<ContextFile> = Vec::new();

    if let Some(claude_root) = claude_code_root {
        files.extend(existing_files(
            &[
                (
                    claude_root.join("CLAUDE.md"),
                    "CLAUDE.md",
                    ContextKind::Instructions,
                ),
                (
                    claude_root.join("settings.json"),
                    "settings.json",
                    ContextKind::Settings,
                ),
            ],
            Some(AgentKind::ClaudeCode),
            None,
        ));

        let projects = claude_root.join("projects");
        for directory in child_directories(&projects) {
            let memory = directory.join("memory");
            let project_name = directory
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            for markdown in markdown_files(&memory) {
                let display_name = markdown
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                files.push(ContextFile {
                    path: markdown.to_string_lossy().to_string(),
                    display_name,
                    agent: Some(AgentKind::ClaudeCode),
                    kind: ContextKind::Memory,
                    project_path: Some(project_name.clone()),
                    size_bytes: file_size(&markdown),
                    modified_at: file_modified(&markdown),
                });
            }
        }
    }

    let open_code_root = opencode_config_directory(environment);
    files.extend(existing_files(
        &[
            (
                open_code_root.join("AGENTS.md"),
                "AGENTS.md",
                ContextKind::Instructions,
            ),
            (
                open_code_root.join("opencode.json"),
                "opencode.json",
                ContextKind::Configuration,
            ),
        ],
        Some(AgentKind::OpenCode),
        None,
    ));

    let unique_paths: BTreeSet<&String> = project_paths.iter().collect();
    for project_path in unique_paths {
        if !Path::new(project_path.as_str()).exists() {
            continue;
        }
        let root = Path::new(project_path.as_str());
        files.extend(existing_files(
            &[
                (
                    root.join("CLAUDE.md"),
                    "CLAUDE.md",
                    ContextKind::Instructions,
                ),
                (
                    root.join("CLAUDE.local.md"),
                    "CLAUDE.local.md",
                    ContextKind::Instructions,
                ),
                (
                    root.join(".claude/CLAUDE.md"),
                    ".claude/CLAUDE.md",
                    ContextKind::Instructions,
                ),
                (
                    root.join("AGENTS.md"),
                    "AGENTS.md",
                    ContextKind::Instructions,
                ),
                (
                    root.join("opencode.json"),
                    "opencode.json",
                    ContextKind::Configuration,
                ),
                (
                    root.join("opencode.jsonc"),
                    "opencode.jsonc",
                    ContextKind::Configuration,
                ),
            ],
            None,
            Some(project_path.as_str()),
        ));

        let rules = root.join(".claude/rules");
        for markdown in markdown_files(&rules) {
            let display_name = markdown
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            files.push(ContextFile {
                path: markdown.to_string_lossy().to_string(),
                display_name,
                agent: Some(AgentKind::ClaudeCode),
                kind: ContextKind::Rule,
                project_path: Some(project_path.clone()),
                size_bytes: file_size(&markdown),
                modified_at: file_modified(&markdown),
            });
        }
    }

    files.sort_by(|left, right| {
        let left_key = (
            left.project_path.as_deref().unwrap_or(""),
            kind_raw(left.kind),
            left.display_name.as_str(),
        );
        let right_key = (
            right.project_path.as_deref().unwrap_or(""),
            kind_raw(right.kind),
            right.display_name.as_str(),
        );
        left_key.cmp(&right_key)
    });
    files
}

/// Drops an incomplete trailing UTF-8 sequence from a byte slice cut at an arbitrary boundary.
pub fn trimming_incomplete_utf8(data: &[u8]) -> &[u8] {
    if data.is_empty() {
        return data;
    }
    let mut index = data.len() as isize - 1;
    let mut continuation = 0usize;
    while index >= 0 && continuation < 3 && (data[index as usize] & 0xC0) == 0x80 {
        continuation += 1;
        index -= 1;
    }
    if index < 0 {
        return data;
    }
    let lead = data[index as usize];
    let expected = if lead & 0x80 == 0 {
        1
    } else if lead & 0xE0 == 0xC0 {
        2
    } else if lead & 0xF0 == 0xE0 {
        3
    } else if lead & 0xF8 == 0xF0 {
        4
    } else {
        0
    };
    if expected == continuation + 1 {
        return data;
    }
    if expected == 0 {
        return data;
    }
    &data[..index as usize]
}

/// Reads the first `max_bytes` of a context file. Settings and configuration files are reduced
/// to a key/type outline so credential values are never displayed. Non-UTF-8 files are reported
/// as unreadable instead of failing.
pub fn preview(file: &ContextFile, max_bytes: usize) -> CoreResult<ContextPreview> {
    let handle = fs::File::open(&file.path)?;
    let mut data = Vec::new();
    handle.take(max_bytes as u64).read_to_end(&mut data)?;
    let truncated = data.len() as i64 >= max_bytes as i64 && file.size_bytes > max_bytes as i64;
    if truncated {
        let trimmed = trimming_incomplete_utf8(&data);
        data = trimmed.to_vec();
    }
    let Ok(text) = String::from_utf8(data) else {
        return Ok(ContextPreview {
            text: String::new(),
            truncated: false,
            is_readable: false,
        });
    };
    if file.kind == ContextKind::Settings || file.kind == ContextKind::Configuration {
        return Ok(ContextPreview {
            text: redacted_outline(&text),
            truncated,
            is_readable: true,
        });
    }
    Ok(ContextPreview {
        text,
        truncated,
        is_readable: true,
    })
}

const NOT_STRICT_JSON_MESSAGE: &str = "Not shown: this file is not strict JSON, so Berth cannot list its keys safely. Values are never displayed for settings or configuration files because they can contain credentials.";
const HIDDEN_VALUES_NOTICE: &str =
    "Values are hidden on purpose: settings and configuration files can contain credentials.";

fn describe_json_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(_) => "boolean".to_string(),
        Value::Number(_) => "number".to_string(),
        Value::String(text) => format!("string ({} characters, hidden)", text.chars().count()),
        Value::Array(items) => format!("list of {}", items.len()),
        Value::Object(object) => format!("object with {} key(s)", object.len()),
    }
}

fn outline_json(value: &Value, indent: usize, lines: &mut Vec<String>) {
    let pad = "  ".repeat(indent);
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort();
            for key in keys {
                let child = object.get(key).unwrap_or(&Value::Null);
                lines.push(format!("{pad}{key}: {}", describe_json_value(child)));
                if matches!(child, Value::Object(_) | Value::Array(_)) {
                    outline_json(child, indent + 1, lines);
                }
            }
        }
        Value::Array(items) => {
            lines.push(format!("{pad}[{} item(s)]", items.len()));
        }
        other => {
            lines.push(format!("{pad}{}", describe_json_value(other)));
        }
    }
}

/// Redacts settings/configuration content to keys and value types only. Invalid JSON is never
/// shown raw.
pub fn redacted_outline(text: &str) -> String {
    let Ok(json) = serde_json::from_str::<Value>(text) else {
        return NOT_STRICT_JSON_MESSAGE.to_string();
    };
    let mut lines: Vec<String> = Vec::new();
    outline_json(&json, 0, &mut lines);
    lines.push(String::new());
    lines.push(HIDDEN_VALUES_NOTICE.to_string());
    lines.join("\n")
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}

fn same_file(source: &Path, destination: &Path) -> bool {
    if source == destination {
        return true;
    }
    if let (Ok(source_canonical), Ok(destination_canonical)) =
        (fs::canonicalize(source), fs::canonicalize(destination))
    {
        return source_canonical == destination_canonical;
    }
    if let Ok(source_canonical) = fs::canonicalize(source) {
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if let (Ok(parent_canonical), Some(name)) =
            (fs::canonicalize(parent), destination.file_name())
        {
            if parent_canonical.join(name) == source_canonical {
                return true;
            }
        }
    }
    normalize_lexical(source) == normalize_lexical(destination)
}

fn atomic_write(destination: &Path, bytes: &[u8]) -> CoreResult<()> {
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = destination
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp = parent.join(format!(
        ".{file_name}.berth-tmp-{}-{sequence}",
        std::process::id()
    ));
    let result = (|| -> std::io::Result<()> {
        fs::write(&temp, bytes)?;
        fs::rename(&temp, destination)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(CoreError::from)
}

/// Copies a `CLAUDE.md` or `AGENTS.md` instruction file to a destination. Existing destinations
/// are refused unless `overwrite` is true, in which case the previous version is first copied to a
/// timestamped sibling backup.
pub fn copy_instruction(
    source: &ContextFile,
    destination: &Path,
    overwrite: bool,
    now: Option<DateTime<Utc>>,
) -> CoreResult<ContextCopyResult> {
    if !source.is_copyable_instruction() {
        return Err(CoreError::msg(format!(
            "{} is inspect-only. Only CLAUDE.md and AGENTS.md can be copied.",
            source.display_name
        )));
    }
    let source_path = Path::new(&source.path);
    if same_file(source_path, destination) {
        return Err(CoreError::msg("Source and destination are the same file."));
    }
    let destination_display = destination.to_string_lossy().to_string();
    let mut backup_path: Option<String> = None;
    if destination.exists() {
        if !overwrite {
            return Err(CoreError::msg(format!(
                "{destination_display} already exists. Confirm the overwrite to replace it. The current file is backed up first."
            )));
        }
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        let stem = destination
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".to_string());
        let mut date = now.unwrap_or_else(Utc::now);
        let backup = loop {
            let stamp = date.format("%Y%m%d-%H%M%S").to_string();
            let name = format!("{stem}.berth-backup-{stamp}.md");
            let candidate = match parent {
                Some(parent) => parent.join(&name),
                None => PathBuf::from(&name),
            };
            if !candidate.exists() {
                break candidate;
            }
            date = date + Duration::seconds(1);
        };
        fs::copy(destination, &backup)?;
        backup_path = Some(backup.to_string_lossy().to_string());
    }
    let data = fs::read(source_path)?;
    atomic_write(destination, &data)?;
    Ok(ContextCopyResult {
        source: source.path.clone(),
        destination: destination_display,
        previous_version_backup: backup_path,
    })
}
