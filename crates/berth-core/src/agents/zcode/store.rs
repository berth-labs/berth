use super::mapper;
use super::schema::*;
use crate::agents::CoreResult;
use crate::db::open_read_only;
use crate::environment::display_path;
use crate::migration::{DestinationCounts, OriginRecord};
use crate::models::*;
use crate::util::{sha256_string, truncate_chars};
use chrono::{DateTime, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Read-only access to a ZCode SQLite database.
pub struct ZCodeStore {
    database_path: PathBuf,
}

impl ZCodeStore {
    pub fn new(database_path: impl Into<PathBuf>) -> Self {
        Self {
            database_path: database_path.into(),
        }
    }

    fn open(&self) -> CoreResult<Connection> {
        open_read_only(&self.database_path)
    }

    pub fn profile(&self) -> CoreResult<ZCodeSchemaProfile> {
        let conn = self.open()?;
        profile_from_conn(&conn)
    }

    pub fn sessions(&self, profile: &ZCodeSchemaProfile) -> CoreResult<Vec<SessionSummary>> {
        let conn = self.open()?;
        let rows = session_rows(&conn, profile)?;
        let database_path = display_path(&self.database_path);
        let has_task_type = profile.has_column("task_type", "session");
        let mut sessions = Vec::new();

        for row in rows {
            if row.id.is_empty() {
                continue;
            }
            let task_type = row.task_type.unwrap_or_else(|| "interactive".to_string());
            if has_task_type && !LISTED_TASK_TYPES.contains(&task_type.as_str()) {
                continue;
            }
            let parent_id = row.parent_id.and_then(|parent| {
                if parent.is_empty() {
                    None
                } else {
                    Some(parent)
                }
            });
            let subagent = is_subagent(&task_type, parent_id.as_deref());
            let counts = counts(&conn, &row.id, profile)?;
            let excerpt = excerpt(&conn, &row.id, profile)?;
            let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
            metadata.insert("taskType".to_string(), Value::String(task_type.clone()));
            metadata.insert(
                "userPromptCount".to_string(),
                Value::from(counts.user_prompts as u64),
            );
            if let Some(origin) = origin(&conn, &row.id, Some(profile))? {
                let agent = origin.agent.unwrap_or(AgentKind::Zcode);
                metadata.insert(
                    ORIGIN_METADATA_KEY.to_string(),
                    origin_object(agent, &origin.id, origin.parent_id.as_deref()),
                );
            }
            let title = match row.title {
                Some(title) if !title.is_empty() => title,
                _ => "Untitled session".to_string(),
            };
            let directory = row.directory.unwrap_or_else(|| "/".to_string());
            let project_id = ProjectSummary::project_id(&directory);
            let mut summary =
                SessionSummary::new(AgentKind::Zcode, row.id, project_id, directory, title);
            summary.parent_session_id = parent_id
                .as_deref()
                .map(|parent| SessionSummary::composite_id(AgentKind::Zcode, parent));
            summary.is_subagent = subagent;
            summary.subagent_type = if subagent { Some(task_type) } else { None };
            summary.created_at = row.time_created;
            summary.updated_at = row.time_updated;
            summary.message_count = counts.messages;
            summary.tool_call_count = counts.tool_calls;
            summary.source_path = Some(database_path.clone());
            summary.metadata = metadata;
            summary.search_text = excerpt;
            sessions.push(summary);
        }

        Ok(sessions)
    }

    pub fn messages(
        &self,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> CoreResult<MessagePage> {
        let conn = self.open()?;
        let profile = profile_from_conn(&conn)?;
        let json_ok = json_functions_available(&conn);
        let message_columns = profile.columns_of("message").cloned().unwrap_or_default();
        let part_columns = profile.columns_of("part").cloned().unwrap_or_default();
        let order = row_order(&message_columns);

        let rows: Vec<MessageRow> = if json_ok {
            let sql = format!(
                "SELECT id, time_created, data FROM message \
                 WHERE session_id = ?1 \
                   AND json_valid(data) \
                   AND json_extract(data, '$.role') IN ('user', 'assistant') \
                 ORDER BY {order} LIMIT ?2 OFFSET ?3"
            );
            let mut stmt = conn.prepare(&sql)?;
            let limit_value = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
            let offset_value = i64::try_from(offset).unwrap_or(i64::MAX);
            let mapped = stmt.query_map(
                params![session_id, limit_value, offset_value],
                message_row_from_row,
            )?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            let sql = format!(
                "SELECT id, time_created, data FROM message \
                 WHERE session_id = ?1 ORDER BY {order}"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mapped = stmt.query_map(params![session_id], message_row_from_row)?;
            let fetched = mapped.collect::<rusqlite::Result<Vec<_>>>()?;
            let readable: Vec<MessageRow> = fetched
                .into_iter()
                .filter(|row| {
                    row.data
                        .as_deref()
                        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                        .and_then(|data| {
                            data.get("role")
                                .and_then(Value::as_str)
                                .map(|role| READABLE_MESSAGE_ROLES.contains(&role))
                        })
                        .unwrap_or(false)
                })
                .collect();
            let start = offset.min(readable.len());
            let end = start
                .saturating_add(limit)
                .saturating_add(1)
                .min(readable.len());
            readable[start..end].to_vec()
        };

        let mut messages = Vec::new();
        let has_more = rows.len() > limit;
        for (position, row) in rows.into_iter().take(limit).enumerate() {
            let data = row
                .data
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .unwrap_or(Value::Null);
            let parts = parts(&conn, &row.id, session_id, &part_columns, json_ok)?;
            messages.push(mapper::map_message(
                &row.id,
                session_id,
                offset.saturating_add(position),
                row.time_created,
                &data,
                &parts,
            ));
        }
        let next_offset = if has_more {
            Some(offset.saturating_add(limit))
        } else {
            None
        };
        Ok(MessagePage {
            messages,
            next_offset,
            issues: Vec::new(),
        })
    }

    pub fn writer_status(&self, writer_version: &str) -> CoreResult<WriterStatus> {
        let profile = self.profile()?;
        let mut missing: Vec<String> = Vec::new();
        if !profile.has_conversation_tables() {
            missing.push("session/message/part".to_string());
        }
        for trigger in SEQUENCE_TRIGGERS {
            if !profile.has_trigger(trigger) {
                missing.push(trigger.to_string());
            }
        }
        for column in REQUIRED_SESSION_COLUMNS {
            if !profile.has_column(column, "session") {
                missing.push(format!("session.{column}"));
            }
        }
        for column in REQUIRED_MESSAGE_COLUMNS {
            if !profile.has_column(column, "message") {
                missing.push(format!("message.{column}"));
            }
        }
        for column in REQUIRED_PART_COLUMNS {
            if !profile.has_column(column, "part") {
                missing.push(format!("part.{column}"));
            }
        }
        if missing.is_empty() {
            Ok(WriterStatus {
                is_ready: true,
                detail: "ZCode tables present.".to_string(),
                writer_version: writer_version.to_string(),
            })
        } else {
            Ok(WriterStatus {
                is_ready: false,
                detail: format!("Missing: {}.", missing.join(", ")),
                writer_version: writer_version.to_string(),
            })
        }
    }

    pub fn existing_project_ids(&self) -> CoreResult<BTreeSet<String>> {
        self.project_ids()
    }

    pub fn origin_map(&self) -> CoreResult<Vec<OriginRecord>> {
        let conn = self.open()?;
        let profile = profile_from_conn(&conn)?;
        let rows: Vec<(Option<String>, Option<String>, Option<String>)> = {
            let mut stmt = conn.prepare("SELECT id, parent_id, title FROM session")?;
            let mapped = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut records = Vec::new();
        for (id, parent_id, title) in rows {
            let id = id.unwrap_or_default();
            let Some(origin) = origin(&conn, &id, Some(&profile))? else {
                continue;
            };
            records.push(OriginRecord {
                target_session_id: id,
                origin_agent: origin.agent,
                origin_id: origin.id,
                origin_parent_id: origin.parent_id,
                parent_target_session_id: parent_id,
                title: title.unwrap_or_default(),
            });
        }
        Ok(records)
    }

    pub fn session_ids(&self) -> CoreResult<BTreeSet<String>> {
        let conn = self.open()?;
        let mut sessions = BTreeSet::new();
        let mut stmt = conn.prepare("SELECT id FROM session")?;
        let mapped = stmt.query_map([], |row| row.get::<_, Option<String>>(0))?;
        for row in mapped {
            if let Some(id) = row? {
                sessions.insert(id);
            }
        }
        Ok(sessions)
    }

    pub fn counts_for_session(&self, session_id: &str) -> CoreResult<DestinationCounts> {
        let conn = self.open()?;
        let profile = profile_from_conn(&conn)?;
        counts(&conn, session_id, &profile)
    }

    pub fn project_ids(&self) -> CoreResult<BTreeSet<String>> {
        let conn = self.open()?;
        let mut ids = BTreeSet::new();
        let mut stmt = conn.prepare("SELECT DISTINCT project_id FROM session")?;
        let mapped = stmt.query_map([], |row| row.get::<_, Option<String>>(0))?;
        for row in mapped {
            if let Some(id) = row? {
                ids.insert(id);
            }
        }
        Ok(ids)
    }

    pub fn state_signature(&self) -> CoreResult<String> {
        let conn = self.open()?;
        let mut pieces = Vec::new();
        for table in CONVERSATION_TABLES {
            let row = conn
                .query_row(
                    &format!("SELECT COUNT(*) AS n, MAX(time_updated) AS latest FROM {table}"),
                    [],
                    |row| {
                        let count = row.get::<_, Option<i64>>(0)?.unwrap_or(0);
                        let latest = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
                        Ok((count, latest))
                    },
                )
                .optional()?
                .unwrap_or((0, 0));
            pieces.push(format!("{table}:{}:{}", row.0, row.1));
        }
        Ok(sha256_string(&pieces.join("|")))
    }

    pub fn quick_check(&self) -> CoreResult<String> {
        let conn = self.open()?;
        let result: Option<String> = conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
            .optional()?;
        Ok(result.unwrap_or_else(|| "unknown".to_string()))
    }
}

pub fn profile_from_conn(conn: &Connection) -> CoreResult<ZCodeSchemaProfile> {
    let tables = query_names(conn, "SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let triggers = query_names(
        conn,
        "SELECT name FROM sqlite_master WHERE type = 'trigger'",
    )?;
    let mut columns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for table in CONVERSATION_TABLES {
        if tables.contains(table) {
            columns.insert(table.to_string(), table_columns(conn, table)?);
        }
    }
    Ok(ZCodeSchemaProfile {
        tables,
        columns,
        triggers,
    })
}

fn query_names(conn: &Connection, sql: &str) -> CoreResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    let mut stmt = conn.prepare(sql)?;
    let mapped = stmt.query_map([], |row| row.get::<_, String>(0))?;
    for row in mapped {
        names.insert(row?);
    }
    Ok(names)
}

pub fn table_columns(conn: &Connection, table: &str) -> CoreResult<BTreeSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mapped = stmt.query_map([], |row| row.get::<_, String>(1))?;
    let mut columns = BTreeSet::new();
    for row in mapped {
        columns.insert(row?);
    }
    Ok(columns)
}

fn json_functions_available(conn: &Connection) -> bool {
    conn.query_row("SELECT json_valid('{}')", [], |row| row.get::<_, i64>(0))
        .map(|value| value == 1)
        .unwrap_or(false)
}

struct RawSessionRow {
    id: String,
    directory: Option<String>,
    parent_id: Option<String>,
    task_type: Option<String>,
    title: Option<String>,
    time_created: Option<DateTime<Utc>>,
    time_updated: Option<DateTime<Utc>>,
}

fn session_rows(conn: &Connection, profile: &ZCodeSchemaProfile) -> CoreResult<Vec<RawSessionRow>> {
    let mut clauses: Vec<String> = Vec::new();
    let mut arguments: Vec<String> = Vec::new();
    if profile.has_column("time_deleted", "session") {
        clauses.push("time_deleted IS NULL".to_string());
    }
    if profile.has_column("task_type", "session") {
        let placeholders = vec!["?"; LISTED_TASK_TYPES.len()].join(", ");
        clauses.push(format!("task_type IN ({placeholders})"));
        for task_type in LISTED_TASK_TYPES {
            arguments.push(task_type.to_string());
        }
    }
    let sql = if clauses.is_empty() {
        "SELECT * FROM session".to_string()
    } else {
        format!("SELECT * FROM session WHERE {}", clauses.join(" AND "))
    };
    let mut stmt = conn.prepare(&sql)?;
    let column_names: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let index_of = |name: &str| column_names.iter().position(|column| column == name);
    let id_index = index_of("id");
    let directory_index = index_of("directory");
    let parent_index = index_of("parent_id");
    let task_type_index = index_of("task_type");
    let title_index = index_of("title");
    let created_index = index_of("time_created");
    let updated_index = index_of("time_updated");

    let mut rows = stmt.query(params_from_iter(arguments.iter()))?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        result.push(RawSessionRow {
            id: text_column(row, id_index)?.unwrap_or_default(),
            directory: text_column(row, directory_index)?,
            parent_id: text_column(row, parent_index)?,
            task_type: text_column(row, task_type_index)?,
            title: text_column(row, title_index)?,
            time_created: time_column(row, created_index)?,
            time_updated: time_column(row, updated_index)?,
        });
    }
    Ok(result)
}

fn text_column(row: &Row<'_>, index: Option<usize>) -> rusqlite::Result<Option<String>> {
    let Some(index) = index else {
        return Ok(None);
    };
    match row.get::<_, SqlValue>(index)? {
        SqlValue::Text(value) => Ok(Some(value)),
        _ => Ok(None),
    }
}

fn time_column(row: &Row<'_>, index: Option<usize>) -> rusqlite::Result<Option<DateTime<Utc>>> {
    let Some(index) = index else {
        return Ok(None);
    };
    let value = row.get::<_, SqlValue>(index)?;
    Ok(date_from_sql_value(&value))
}

#[derive(Clone)]
struct MessageRow {
    id: String,
    time_created: Option<DateTime<Utc>>,
    data: Option<String>,
}

fn message_row_from_row(row: &Row<'_>) -> rusqlite::Result<MessageRow> {
    let id = match row.get::<_, SqlValue>(0)? {
        SqlValue::Text(value) => value,
        _ => String::new(),
    };
    let time_created = {
        let value = row.get::<_, SqlValue>(1)?;
        date_from_sql_value(&value)
    };
    let data = match row.get::<_, SqlValue>(2)? {
        SqlValue::Text(value) => Some(value),
        _ => None,
    };
    Ok(MessageRow {
        id,
        time_created,
        data,
    })
}

fn row_order(columns: &BTreeSet<String>) -> String {
    let mut pieces: Vec<&str> = Vec::new();
    if columns.contains("sequence") {
        pieces.push("COALESCE(sequence, 0)");
    }
    if columns.contains("time_created") {
        pieces.push("time_created");
    }
    pieces.push("id");
    pieces.join(", ")
}

fn parts(
    conn: &Connection,
    message_id: &str,
    session_id: &str,
    columns: &BTreeSet<String>,
    json_ok: bool,
) -> CoreResult<Vec<Value>> {
    let order = if columns.contains("sequence") {
        "COALESCE(sequence, 0), id"
    } else {
        "id"
    };
    let valid = if json_ok { " AND json_valid(data)" } else { "" };
    let rows: Vec<Option<String>> = if columns.contains("session_id") {
        let sql = format!(
            "SELECT data FROM part WHERE message_id = ?1 AND session_id = ?2{valid} ORDER BY {order}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params![message_id, session_id], |row| {
            row.get::<_, Option<String>>(0)
        })?;
        mapped.collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        let sql = format!("SELECT data FROM part WHERE message_id = ?1{valid} ORDER BY {order}");
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params![message_id], |row| row.get::<_, Option<String>>(0))?;
        mapped.collect::<rusqlite::Result<Vec<_>>>()?
    };
    Ok(rows
        .into_iter()
        .flatten()
        .filter_map(|raw| serde_json::from_str::<Value>(&raw).ok())
        .collect())
}

fn origin(
    conn: &Connection,
    session_id: &str,
    profile: Option<&ZCodeSchemaProfile>,
) -> CoreResult<Option<ParsedOrigin>> {
    let json_ok = json_functions_available(conn);
    let valid = if json_ok { " AND json_valid(data)" } else { "" };
    let has_sequence = match profile {
        Some(profile) => profile
            .columns_of("message")
            .is_some_and(|columns| columns.contains("sequence")),
        None => table_columns(conn, "message")?.contains("sequence"),
    };
    let order = if has_sequence {
        "COALESCE(sequence, 0), id"
    } else {
        "id"
    };
    let sql = format!("SELECT data FROM message WHERE session_id = ?1{valid} ORDER BY {order}");
    let mut stmt = conn.prepare(&sql)?;
    let mapped = stmt.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))?;
    let mut rows = Vec::new();
    for row in mapped {
        if let Some(data) = row? {
            rows.push(data);
        }
    }
    for data in rows {
        let Ok(parsed) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let Some(object) = parsed.as_object() else {
            continue;
        };
        if let Some(metadata) = object.get("metadata").and_then(Value::as_object) {
            if let Some(origin) = parse_origin(metadata) {
                return Ok(Some(origin));
            }
        }
        if let Some(origin) = parse_origin(object) {
            return Ok(Some(origin));
        }
    }
    Ok(None)
}

fn counts(
    conn: &Connection,
    session_id: &str,
    profile: &ZCodeSchemaProfile,
) -> CoreResult<DestinationCounts> {
    let messages: i64 = conn.query_row(
        "SELECT COUNT(*) FROM message WHERE session_id = ?1",
        params![session_id],
        |row| row.get(0),
    )?;
    let json_ok = json_functions_available(conn);
    let part_columns = profile.columns_of("part").cloned().unwrap_or_default();
    let has_part_session_id = part_columns.contains("session_id");
    let tools = count_parts_of_type(conn, session_id, has_part_session_id, json_ok, "tool")?;

    let message_rows: Vec<(Option<String>, Option<String>)> = {
        let mut stmt = conn.prepare("SELECT id, data FROM message WHERE session_id = ?1")?;
        let mapped = stmt.query_map(params![session_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        mapped.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut prompts: i64 = 0;
    for (id, data_raw) in message_rows {
        let data = data_raw
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .unwrap_or(Value::Null);
        if data.get("role").and_then(Value::as_str) != Some("user") {
            continue;
        }
        if let Some(semantics) = data.get("semantics") {
            if semantics.is_object() {
                if semantics
                    .get("transcriptVisibility")
                    .and_then(Value::as_str)
                    != Some("hidden")
                {
                    prompts += 1;
                }
                continue;
            }
        }
        let message_id = id.unwrap_or_default();
        let texts = count_parts_of_type_for_message(
            conn,
            &message_id,
            session_id,
            has_part_session_id,
            json_ok,
            "text",
        )?;
        if texts > 0 {
            prompts += 1;
        }
    }
    Ok(DestinationCounts {
        messages: messages as usize,
        user_prompts: prompts as usize,
        tool_calls: tools as usize,
    })
}

fn count_parts_of_type(
    conn: &Connection,
    session_id: &str,
    has_part_session_id: bool,
    json_ok: bool,
    kind: &str,
) -> CoreResult<i64> {
    if json_ok {
        let sql = if has_part_session_id {
            "SELECT COUNT(*) FROM part WHERE session_id = ?1 AND json_valid(data) AND json_extract(data, '$.type') = ?2"
        } else {
            "SELECT COUNT(*) FROM part p JOIN message m ON m.id = p.message_id WHERE m.session_id = ?1 AND json_valid(p.data) AND json_extract(p.data, '$.type') = ?2"
        };
        Ok(conn.query_row(sql, params![session_id, kind], |row| row.get(0))?)
    } else {
        let rows: Vec<Option<String>> = if has_part_session_id {
            let mut stmt = conn.prepare("SELECT data FROM part WHERE session_id = ?1")?;
            let mapped =
                stmt.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            let mut stmt = conn.prepare(
                "SELECT p.data FROM part p JOIN message m ON m.id = p.message_id WHERE m.session_id = ?1",
            )?;
            let mapped =
                stmt.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let count = rows
            .into_iter()
            .flatten()
            .filter(|raw| {
                serde_json::from_str::<Value>(raw)
                    .ok()
                    .and_then(|data| {
                        data.get("type")
                            .and_then(Value::as_str)
                            .map(|value| value == kind)
                    })
                    .unwrap_or(false)
            })
            .count() as i64;
        Ok(count)
    }
}

fn count_parts_of_type_for_message(
    conn: &Connection,
    message_id: &str,
    session_id: &str,
    has_part_session_id: bool,
    json_ok: bool,
    kind: &str,
) -> CoreResult<i64> {
    if json_ok {
        if has_part_session_id {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM part WHERE message_id = ?1 AND session_id = ?2 AND json_valid(data) AND json_extract(data, '$.type') = ?3",
                params![message_id, session_id, kind],
                |row| row.get(0),
            )?)
        } else {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM part WHERE message_id = ?1 AND json_valid(data) AND json_extract(data, '$.type') = ?2",
                params![message_id, kind],
                |row| row.get(0),
            )?)
        }
    } else {
        let rows: Vec<Option<String>> = if has_part_session_id {
            let mut stmt =
                conn.prepare("SELECT data FROM part WHERE message_id = ?1 AND session_id = ?2")?;
            let mapped = stmt.query_map(params![message_id, session_id], |row| {
                row.get::<_, Option<String>>(0)
            })?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            let mut stmt = conn.prepare("SELECT data FROM part WHERE message_id = ?1")?;
            let mapped =
                stmt.query_map(params![message_id], |row| row.get::<_, Option<String>>(0))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let count = rows
            .into_iter()
            .flatten()
            .filter(|raw| {
                serde_json::from_str::<Value>(raw)
                    .ok()
                    .and_then(|data| {
                        data.get("type")
                            .and_then(Value::as_str)
                            .map(|value| value == kind)
                    })
                    .unwrap_or(false)
            })
            .count() as i64;
        Ok(count)
    }
}

fn excerpt(
    conn: &Connection,
    session_id: &str,
    profile: &ZCodeSchemaProfile,
) -> CoreResult<String> {
    let json_ok = json_functions_available(conn);
    let part_columns = profile.columns_of("part").cloned().unwrap_or_default();
    let message_columns = profile.columns_of("message").cloned().unwrap_or_default();
    let message_order = if message_columns.contains("sequence") {
        "COALESCE(m.sequence, 0)"
    } else {
        "m.id"
    };
    let part_order = if part_columns.contains("sequence") {
        "COALESCE(p.sequence, 0)"
    } else {
        "p.id"
    };
    let session_filter = if part_columns.contains("session_id") {
        "p.session_id = ?1"
    } else {
        "m.session_id = ?1"
    };

    if json_ok {
        let sql = format!(
            "SELECT json_extract(p.data, '$.text') FROM part p \
             JOIN message m ON m.id = p.message_id \
             WHERE {session_filter} \
               AND json_valid(p.data) \
               AND json_extract(p.data, '$.type') = 'text' \
             ORDER BY {message_order}, {part_order} LIMIT 8"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))?;
        let mut texts = Vec::new();
        for row in mapped {
            if let Some(text) = row? {
                texts.push(text);
            }
        }
        Ok(truncate_chars(&texts.join("\n"), 2000))
    } else {
        let sql = format!(
            "SELECT p.data FROM part p \
             JOIN message m ON m.id = p.message_id \
             WHERE {session_filter} \
             ORDER BY {message_order}, {part_order}"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))?;
        let mut texts = Vec::new();
        for row in mapped {
            let Some(raw) = row? else {
                continue;
            };
            let Ok(data) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            if data.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            if let Some(text) = data.get("text").and_then(Value::as_str) {
                texts.push(text.to_string());
                if texts.len() >= 8 {
                    break;
                }
            }
        }
        Ok(truncate_chars(&texts.join("\n"), 2000))
    }
}
