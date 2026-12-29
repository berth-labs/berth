use crate::models::{AgentKind, ProjectSummary};
use crate::util::sha256_bytes;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

pub fn jget<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|object| object.get(key))
}

pub fn jstr<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    jget(value, key).and_then(Value::as_str)
}

pub fn jbool(value: &Value, key: &str) -> Option<bool> {
    jget(value, key).and_then(Value::as_bool)
}

pub fn jnum(value: &Value, key: &str) -> Option<f64> {
    jget(value, key).and_then(Value::as_f64)
}

pub fn json_compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

pub fn nonempty_str(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn nonempty_opt(value: Option<&str>) -> Option<String> {
    value.and_then(nonempty_str)
}

pub fn nonempty_value(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).and_then(nonempty_str)
}

pub fn parse_timestamp(text: &str) -> Option<DateTime<Utc>> {
    if let Ok(date) = DateTime::parse_from_rfc3339(text) {
        return Some(date.with_timezone(&Utc));
    }
    for format in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(text, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    None
}

pub fn date_from_epoch_seconds(seconds: f64) -> Option<DateTime<Utc>> {
    if !seconds.is_finite() {
        return None;
    }
    let millis = (seconds * 1000.0).round();
    if !millis.is_finite() {
        return None;
    }
    DateTime::<Utc>::from_timestamp_millis(millis as i64)
}

pub fn timestamp_of_record(record: &Value) -> Option<DateTime<Utc>> {
    if let Some(text) = jstr(record, "timestamp") {
        return parse_timestamp(text);
    }
    if let Some(number) = jnum(record, "timestamp") {
        if number > 1_000_000_000_000.0 {
            if number > 0.0 {
                return date_from_epoch_seconds(number / 1000.0);
            }
        }
        if number > 0.0 {
            return date_from_epoch_seconds(number);
        }
    }
    None
}

pub fn is_newline(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r' | '\u{000B}' | '\u{000C}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// First non-empty line, trimmed and truncated to `limit` characters.
pub fn preview_line(text: &str, limit: usize) -> String {
    let mut first = String::new();
    let mut current = String::new();
    let mut found = false;
    for ch in text.chars() {
        if is_newline(ch) {
            if !current.is_empty() {
                first = std::mem::take(&mut current);
                found = true;
                break;
            }
            continue;
        }
        current.push(ch);
    }
    if !found && !current.is_empty() {
        first = current;
    }
    let trimmed = first.trim();
    let count = trimmed.chars().count();
    if count > limit {
        let mut out: String = trimmed.chars().take(limit).collect();
        out.push('…');
        out
    } else {
        trimmed.to_string()
    }
}

pub fn iso8601(date: &DateTime<Utc>) -> String {
    date.with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

pub fn deterministic_seed(source: AgentKind, origin_id: &str, role: &str) -> String {
    format!("{}:{}:{}", source.raw(), origin_id, role)
}

pub fn deterministic_uuid(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex = hex::encode(bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

pub fn origin_id_from_composite_id(id: &str) -> String {
    if let Some(index) = id.rfind('/') {
        return id[index + 1..].to_string();
    }
    if let Some(index) = id.find(':') {
        return id[index + 1..].to_string();
    }
    id.to_string()
}

pub fn project_id(path: &str) -> String {
    ProjectSummary::project_id(path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub agent: Option<AgentKind>,
    pub id: String,
    pub parent_id: Option<String>,
}

pub fn parse_origin_marker_value(value: &Value) -> Option<Origin> {
    if let Some(object) = value.as_object() {
        if let Some(id) = object.get("id").and_then(Value::as_str) {
            if !id.is_empty() {
                let agent = object
                    .get("agent")
                    .and_then(Value::as_str)
                    .and_then(AgentKind::from_raw);
                let parent_id = object
                    .get("parent")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                return Some(Origin { agent, id: id.to_string(), parent_id });
            }
        }
    }
    if let Some(id) = value.as_str() {
        if !id.is_empty() {
            return Some(Origin { agent: None, id: id.to_string(), parent_id: None });
        }
    }
    None
}

// MARK: - Rollout IO

pub fn file_stat(path: &Path) -> Option<(i64, DateTime<Utc>)> {
    let metadata = std::fs::metadata(path).ok()?;
    let size = metadata.len() as i64;
    let modified = metadata
        .modified()
        .ok()
        .map(DateTime::<Utc>::from)
        .unwrap_or(DateTime::<Utc>::MIN_UTC);
    Some((size, modified))
}

pub fn head_digest(path: &Path, max_bytes: usize) -> String {
    let Ok(file) = std::fs::File::open(path) else {
        return String::new();
    };
    let mut bytes = Vec::new();
    if file.take(max_bytes as u64).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    sha256_bytes(&bytes)
}

pub fn modified_epoch_seconds(date: &DateTime<Utc>) -> f64 {
    date.timestamp() as f64 + date.timestamp_subsec_nanos() as f64 / 1_000_000_000.0
}

pub fn double_text(value: f64) -> String {
    format!("{:?}", value)
}

pub fn decompress_file(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|error| error.to_string())?;
    crate::util::zstd_decompress(&data)
}

/// Iterates complete newline-terminated lines from `from`, feeding the line bytes (without the
/// terminating newline but including a preceding `\r`), the line start offset and the offset just
/// after the newline. Returns the offset after the last delivered line.
pub fn for_each_line(
    path: &Path,
    from: u64,
    mut body: impl FnMut(&[u8], u64, u64) -> bool,
) -> Result<u64, String> {
    if super::paths::is_compressed(path) {
        let bytes = decompress_file(path)?;
        for_each_line_bytes(&bytes, from, &mut body)
    } else {
        for_each_line_file(path, from, &mut body)
    }
}

fn for_each_line_file(
    path: &Path,
    from: u64,
    body: &mut impl FnMut(&[u8], u64, u64) -> bool,
) -> Result<u64, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    reader.seek(SeekFrom::Start(from)).map_err(|error| error.to_string())?;
    let mut consumed = from;
    let mut line_start = from;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = reader.read_until(b'\n', &mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        if buffer.last() != Some(&b'\n') {
            break;
        }
        let end = line_start + read as u64;
        buffer.pop();
        consumed = end;
        if !body(&buffer, line_start, end) {
            break;
        }
        line_start = end;
    }
    Ok(consumed)
}

fn for_each_line_bytes(
    bytes: &[u8],
    from: u64,
    body: &mut impl FnMut(&[u8], u64, u64) -> bool,
) -> Result<u64, String> {
    if from > bytes.len() as u64 {
        return Ok(from);
    }
    let start = from as usize;
    if start >= bytes.len() {
        return Ok(from);
    }
    let mut index = start;
    let mut line_start = start;
    let mut consumed = from;
    while index < bytes.len() {
        if bytes[index] == b'\n' {
            let end = (index + 1) as u64;
            consumed = end;
            if !body(&bytes[line_start..index], line_start as u64, end) {
                return Ok(consumed);
            }
            line_start = index + 1;
        }
        index += 1;
    }
    Ok(consumed)
}

pub fn std_file_exists(path: &Path) -> bool {
    std::fs::metadata(path).is_ok()
}

// MARK: - Filename helpers

pub fn strip_rollout_suffix(name: &str) -> String {
    if let Some(rest) = name.strip_suffix(".jsonl.zst") {
        return rest.to_string();
    }
    if let Some(rest) = name.strip_suffix(".jsonl") {
        return rest.to_string();
    }
    name.to_string()
}

pub fn filename_timestamp(path: &Path) -> Option<DateTime<Utc>> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let stripped = strip_rollout_suffix(&name);
    let rest = stripped.strip_prefix("rollout-")?;
    let chars: Vec<char> = rest.chars().collect();
    if chars.len() < 19 {
        return None;
    }
    let stamp: String = chars[..19].iter().collect();
    let naive = NaiveDateTime::parse_from_str(&stamp, "%Y-%m-%dT%H-%M-%S").ok()?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|date| date.with_timezone(&Utc))
}

pub fn rollout_file_name(session_id: &str, date: &DateTime<Utc>) -> String {
    let local = date.with_timezone(&Local);
    format!(
        "rollout-{}-{}.jsonl",
        local.format("%Y-%m-%dT%H-%M-%S"),
        session_id
    )
}

pub fn day_directory(home: &Path, date: &DateTime<Utc>) -> std::path::PathBuf {
    let local = date.with_timezone(&Local);
    home.join(super::paths::SESSIONS_DIRECTORY_NAME)
        .join(local.format("%Y").to_string())
        .join(local.format("%m").to_string())
        .join(local.format("%d").to_string())
}

#[allow(dead_code)]
pub fn detached_last_path_component(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    Path::new(trimmed)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "/".to_string())
}
