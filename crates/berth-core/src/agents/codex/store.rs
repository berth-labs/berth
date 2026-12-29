use super::paths;
use super::shared::{date_from_epoch_seconds, jstr, parse_timestamp};
use chrono::{DateTime, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, Row};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ThreadRow {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub rollout_path: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    pub preview: String,
    pub cli_version: String,
    pub model_provider: String,
}

#[derive(Debug, Clone)]
pub struct IndexEntry {
    pub name: String,
    pub updated_at: Option<DateTime<Utc>>,
}

pub fn threads(home: &Path) -> BTreeMap<String, ThreadRow> {
    let Some(database) = paths::newest_state_database(home) else {
        return BTreeMap::new();
    };
    let Ok(connection) = crate::db::open_read_only(&database) else {
        return BTreeMap::new();
    };
    threads_from_connection(&connection).unwrap_or_default()
}

fn threads_from_connection(
    connection: &Connection,
) -> rusqlite::Result<BTreeMap<String, ThreadRow>> {
    let mut tables = Vec::new();
    {
        let mut statement =
            connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        for name in rows {
            tables.push(name?);
        }
    }
    if !tables.iter().any(|name| name == "threads") {
        return Ok(BTreeMap::new());
    }
    let mut columns = BTreeSet::new();
    {
        let mut statement = connection.prepare("PRAGMA table_info(threads)")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
        for name in rows {
            columns.insert(name?);
        }
    }
    if !columns.contains("id") {
        return Ok(BTreeMap::new());
    }
    let mut selected: Vec<&str> = vec!["id"];
    for name in [
        "cwd",
        "rollout_path",
        "created_at",
        "updated_at",
        "created_at_ms",
        "updated_at_ms",
        "preview",
        "cli_version",
        "model_provider",
    ] {
        if columns.contains(name) {
            selected.push(name);
        }
    }
    let title_expression = if columns.contains("title") && columns.contains("first_user_message") {
        "CASE WHEN title <> '' AND (first_user_message IS NULL OR TRIM(title) <> TRIM(first_user_message)) THEN title ELSE '' END AS title"
    } else if columns.contains("title") {
        "CASE WHEN title <> '' THEN title ELSE '' END AS title"
    } else {
        "'' AS title"
    };
    let sql = format!(
        "SELECT {}, {} FROM threads",
        selected.join(", "),
        title_expression
    );
    let mut indices: HashMap<&str, usize> = HashMap::new();
    for (index, name) in selected.iter().enumerate() {
        indices.insert(name, index);
    }
    let title_index = selected.len();
    let mut rows_map = BTreeMap::new();
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map([], |row| {
        Ok(row_snapshot(row, &indices, title_index)?)
    })?;
    for row in rows {
        let snapshot = row?;
        if let Some(row) = snapshot {
            rows_map.insert(row.id.clone(), row);
        }
    }
    Ok(rows_map)
}

fn row_snapshot(
    row: &Row<'_>,
    indices: &HashMap<&str, usize>,
    title_index: usize,
) -> rusqlite::Result<Option<ThreadRow>> {
    let id = match row.get::<_, SqlValue>(0)? {
        SqlValue::Text(value) => value,
        _ => return Ok(None),
    };
    let title = match row.get::<_, SqlValue>(title_index) {
        Ok(SqlValue::Text(value)) => value,
        Ok(_) => String::new(),
        Err(_) => String::new(),
    };
    let cwd = row_string(row, indices.get("cwd").copied());
    let rollout_path = row_string(row, indices.get("rollout_path").copied());
    let preview = row_string(row, indices.get("preview").copied());
    let cli_version = row_string(row, indices.get("cli_version").copied());
    let model_provider = row_string(row, indices.get("model_provider").copied());
    let created_at = row_date(row, indices, "created_at", "created_at_ms");
    let updated_at = row_date(row, indices, "updated_at", "updated_at_ms");
    Ok(Some(ThreadRow {
        id,
        title,
        cwd,
        rollout_path,
        created_at,
        updated_at,
        preview,
        cli_version,
        model_provider,
    }))
}

fn row_string(row: &Row<'_>, index: Option<usize>) -> String {
    let Some(index) = index else {
        return String::new();
    };
    match row.get::<_, SqlValue>(index) {
        Ok(SqlValue::Text(value)) => value,
        Ok(SqlValue::Integer(value)) => value.to_string(),
        Ok(SqlValue::Real(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn row_integer(row: &Row<'_>, index: usize) -> Option<i64> {
    match row.get::<_, SqlValue>(index) {
        Ok(SqlValue::Integer(value)) => Some(value),
        Ok(SqlValue::Real(value)) => Some(value as i64),
        _ => None,
    }
}

fn row_date(
    row: &Row<'_>,
    indices: &HashMap<&str, usize>,
    column: &str,
    milliseconds_column: &str,
) -> Option<DateTime<Utc>> {
    if let Some(index) = indices.get(milliseconds_column).copied() {
        if let Some(milliseconds) = row_integer(row, index) {
            if milliseconds > 0 {
                return date_from_epoch_seconds(milliseconds as f64 / 1000.0);
            }
        }
    }
    let index = *indices.get(column)?;
    match row.get::<_, SqlValue>(index).ok()? {
        SqlValue::Integer(value) if value > 0 => {
            if value > 1_000_000_000_000 {
                date_from_epoch_seconds(value as f64 / 1000.0)
            } else {
                date_from_epoch_seconds(value as f64)
            }
        }
        SqlValue::Real(value) if value > 0.0 => {
            if value > 1_000_000_000_000.0 {
                date_from_epoch_seconds(value / 1000.0)
            } else {
                date_from_epoch_seconds(value)
            }
        }
        SqlValue::Text(value) => parse_timestamp(&value),
        _ => None,
    }
}

pub fn index_entries(home: &Path) -> BTreeMap<String, IndexEntry> {
    let path = paths::session_index(home);
    if !path.exists() {
        return BTreeMap::new();
    }
    let mut entries = BTreeMap::new();
    let _ = super::shared::for_each_line(&path, 0, |bytes, _start, _end| {
        if let Ok(record) = serde_json::from_slice::<Value>(bytes) {
            if let Some(id) = jstr(&record, "id") {
                if !id.is_empty() {
                    let name = jstr(&record, "thread_name").unwrap_or("").to_string();
                    let updated = jstr(&record, "updated_at").and_then(parse_timestamp);
                    entries.insert(
                        id.to_string(),
                        IndexEntry { name, updated_at: updated },
                    );
                }
            }
        }
        true
    });
    entries
}

pub fn thread_ids(home: &Path) -> BTreeSet<String> {
    threads(home).into_keys().collect()
}
