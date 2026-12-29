use crate::models::FileFingerprint;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

/// SQLite-compatible datetime string (UTC, millisecond precision) used in SQLite rows.
pub fn db_format(dt: &DateTime<Utc>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// Parses either the SQLite datetime format or RFC3339 into UTC.
pub fn parse_datetime(value: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(value) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(value, fmt) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    None
}

pub fn parse_db_datetime(value: Option<String>) -> Option<DateTime<Utc>> {
    value.as_deref().and_then(parse_datetime)
}

pub fn db_datetime(dt: &Option<DateTime<Utc>>) -> Option<String> {
    dt.as_ref().map(db_format)
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn sha256_string(value: &str) -> String {
    sha256_bytes(value.as_bytes())
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn file_fingerprint(path: &Path) -> std::io::Result<FileFingerprint> {
    let meta = std::fs::metadata(path)?;
    let modified = meta.modified().ok().map(DateTime::<Utc>::from);
    Ok(FileFingerprint {
        path: path.to_string_lossy().to_string(),
        size: meta.len() as i64,
        modified_at: modified,
        sha256: sha256_file(path)?,
    })
}

pub fn head_digest(path: &Path, max_bytes: usize) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf)?;
    Ok(sha256_bytes(&buf[..n]))
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

pub fn expand_tilde(raw: &str, home: &Path) -> PathBuf {
    if raw == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

pub fn read_jsonl_complete_lines<F>(path: &Path, from_offset: u64, mut body: F) -> std::io::Result<u64>
where
    F: FnMut(&[u8], u64, u64) -> std::io::Result<bool>,
{
    let file = File::open(path)?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    // Skip to offset.
    let mut remaining = from_offset;
    let mut skip_buf = [0u8; 64 * 1024];
    while remaining > 0 {
        let want = remaining.min(skip_buf.len() as u64) as usize;
        let n = reader.read(&mut skip_buf[..want])?;
        if n == 0 {
            break;
        }
        remaining -= n as u64;
    }
    let mut consumed = from_offset;
    let mut line_start = from_offset;
    let mut line_bytes: Vec<u8> = Vec::new();
    loop {
        line_bytes.clear();
        let n = reader.read_until(b'\n', &mut line_bytes)?;
        if n == 0 {
            break;
        }
        if line_bytes.last() != Some(&b'\n') {
            // Incomplete trailing line: not delivered, not consumed.
            break;
        }
        let end = line_start + n as u64;
        line_bytes.pop();
        if line_bytes.last() == Some(&b'\r') {
            line_bytes.pop();
        }
        let keep = body(&line_bytes, line_start, end)?;
        consumed = end;
        line_start = end;
        if !keep {
            break;
        }
    }
    Ok(consumed)
}

pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn zstd_decompress(data: &[u8]) -> Result<Vec<u8>, String> {
    zstd::stream::decode_all(data).map_err(|e| e.to_string())
}
