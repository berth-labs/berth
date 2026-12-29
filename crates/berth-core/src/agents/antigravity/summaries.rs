use super::common::{date_from_epoch, parse_timestamp};
use super::paths;
use super::protobuf_wire::ProtobufWire;
use crate::agents::CoreResult;
use crate::db::open_read_only;
use chrono::{DateTime, Utc};
use rusqlite::types::Value as DbValue;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone)]
pub(crate) struct AntigravitySummaryRow {
    pub(crate) conversation_id: String,
    pub(crate) title: String,
    pub(crate) preview: String,
    pub(crate) workspace_uris: Option<String>,
    pub(crate) last_modified: Option<DateTime<Utc>>,
    #[allow(dead_code)]
    pub(crate) step_count: i64,
    pub(crate) nesting_depth: i64,
    pub(crate) agent_name: String,
    pub(crate) parent_conversation_id: Option<String>,
    pub(crate) trajectory_type: Option<i64>,
}

pub(crate) fn table_exists(conn: &Connection, name: &str) -> CoreResult<bool> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

pub(crate) fn table_columns(conn: &Connection, table: &str) -> CoreResult<Vec<String>> {
    let sql = format!("PRAGMA table_info({})", table.replace('"', "\"\""));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut columns = Vec::new();
    for row in rows {
        columns.push(row?);
    }
    Ok(columns)
}

pub(crate) fn rows(root: &Path) -> CoreResult<Vec<AntigravitySummaryRow>> {
    let url = paths::summaries_database(root);
    if !url.exists() {
        return Ok(Vec::new());
    }
    let conn = open_read_only(&url)?;
    if !table_exists(&conn, "conversation_summaries")? {
        return Ok(Vec::new());
    }
    let columns: BTreeSet<String> = table_columns(&conn, "conversation_summaries")?.into_iter().collect();
    if !columns.contains("conversation_id") {
        return Ok(Vec::new());
    }
    let column = |name: &str| -> String {
        if columns.contains(name) {
            name.to_string()
        } else {
            format!("NULL AS {}", name)
        }
    };
    let select = [
        column("conversation_id"),
        column("title"),
        column("preview"),
        column("workspace_uris"),
        column("last_modified_time"),
        column("step_count"),
        column("nesting_depth"),
        column("agent_name"),
        column("parent_conversation_id"),
        column("raw_summary"),
    ]
    .join(", ");
    let sql = format!("SELECT {} FROM conversation_summaries", select);
    let mut stmt = conn.prepare(&sql)?;
    let mapped = stmt.query_map([], |row| {
        let mut values = Vec::with_capacity(10);
        for index in 0..10 {
            values.push(row.get::<_, DbValue>(index)?);
        }
        Ok(values)
    })?;
    let has_raw = columns.contains("raw_summary");
    let mut result = Vec::new();
    for row in mapped {
        let values = row?;
        let Some(conversation_id) = optional_string(&values[0]) else { continue };
        let raw = if has_raw {
            match &values[9] {
                DbValue::Blob(bytes) => Some(bytes.as_slice()),
                DbValue::Text(text) => Some(text.as_bytes()),
                _ => None,
            }
        } else {
            None
        };
        let trajectory_type = raw
            .and_then(trajectory_type_from_raw_summary)
            .map(|value| value as i64);
        result.push(AntigravitySummaryRow {
            conversation_id,
            title: optional_string(&values[1]).unwrap_or_default(),
            preview: optional_string(&values[2]).unwrap_or_default(),
            workspace_uris: optional_string(&values[3]),
            last_modified: date_from_value(&values[4]),
            step_count: int_from_value(&values[5]),
            nesting_depth: int_from_value(&values[6]),
            agent_name: optional_string(&values[7]).unwrap_or_default(),
            parent_conversation_id: optional_string(&values[8]),
            trajectory_type,
        });
    }
    Ok(result)
}

pub(crate) fn trajectory_type_from_raw_summary(data: &[u8]) -> Option<u64> {
    if data.is_empty() {
        return None;
    }
    let fields = ProtobufWire::decode(data);
    ProtobufWire::first_varint(&fields, 22)
}

fn optional_string(value: &DbValue) -> Option<String> {
    match value {
        DbValue::Text(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

fn int_from_value(value: &DbValue) -> i64 {
    match value {
        DbValue::Integer(number) => *number,
        DbValue::Real(number) => *number as i64,
        DbValue::Text(text) => text.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

fn date_from_value(value: &DbValue) -> Option<DateTime<Utc>> {
    match value {
        DbValue::Null => None,
        DbValue::Integer(number) => date_from_epoch(Some(*number)),
        DbValue::Real(number) => date_from_epoch(Some(*number as i64)),
        DbValue::Text(text) => parse_timestamp(text),
        DbValue::Blob(_) => None,
    }
}
