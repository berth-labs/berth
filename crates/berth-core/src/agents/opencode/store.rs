use super::mapper;
use super::util::{epoch_ms_to_datetime, model_display_name, parse_origin_json};
use crate::agents::CoreResult;
use crate::db::open_read_only;
use crate::migration::{DestinationCounts, OriginRecord};
use crate::models::*;
use crate::util::truncate_chars;
use chrono::{DateTime, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, Connection, Row};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

const RELEVANT_TABLES: [&str; 9] =
    ["session_v2", "session_message", "session_part", "session", "message", "part", "project", "migration", "kv"];

#[derive(Debug, Clone, Default)]
pub struct OpenCodeSchemaProfile {
    pub tables: BTreeSet<String>,
    pub columns: BTreeMap<String, BTreeSet<String>>,
}

impl OpenCodeSchemaProfile {
    pub fn has(&self, table: &str) -> bool {
        self.tables.contains(table)
    }

    pub fn has_column(&self, column: &str, table: &str) -> bool {
        self.columns.get(table).map(|columns| columns.contains(column)).unwrap_or(false)
    }

    pub fn has_v2_sessions(&self) -> bool {
        self.has("session_v2")
    }

    pub fn has_v2_messages(&self) -> bool {
        self.has("session_message")
    }

    pub fn has_v2_parts(&self) -> bool {
        self.has("session_part")
    }

    pub fn has_legacy_sessions(&self) -> bool {
        self.has("session")
    }

    pub fn has_legacy_messages(&self) -> bool {
        self.has("message") && self.has("part")
    }

    pub fn has_kv(&self) -> bool {
        self.has("kv")
    }

    pub fn summary(&self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.has_v2_sessions() {
            parts.push("v2 sessions");
        }
        if self.has_legacy_sessions() {
            parts.push("legacy sessions");
        }
        if self.has_v2_messages() {
            parts.push("v2 messages");
        }
        if self.has_legacy_messages() {
            parts.push("legacy messages");
        }
        if parts.is_empty() {
            "No session tables found".to_string()
        } else {
            parts.join(", ")
        }
    }

    /// All tables and columns needed by the v2 writer.
    pub fn has_v2_write_schema(&self) -> bool {
        const COMMON: [(&str, &[&str]); 4] = [
            ("project", &["id", "worktree", "name", "time_created", "time_updated", "sandboxes"]),
            (
                "session_v2",
                &[
                    "id",
                    "project_id",
                    "parent_id",
                    "slug",
                    "directory",
                    "title",
                    "version",
                    "metadata",
                    "model",
                    "agent",
                    "time_created",
                    "time_updated",
                ],
            ),
            (
                "session_message",
                &["id", "session_id", "type", "seq", "time_created", "time_updated", "data"],
            ),
            (
                "session_part",
                &[
                    "message_id",
                    "session_id",
                    "ordinal",
                    "type",
                    "call_id",
                    "time_created",
                    "time_updated",
                    "data",
                ],
            ),
        ];
        if !COMMON
            .iter()
            .all(|(table, columns)| self.has(table) && columns.iter().all(|column| self.has_column(column, table)))
        {
            return false;
        }
        if self.has_column("cost", "session_v2") {
            let cost_columns = [
                "path",
                "tokens_input",
                "tokens_output",
                "tokens_reasoning",
                "tokens_cache_read",
                "tokens_cache_write",
                "resume_attempts",
                "doorbell",
            ];
            if !cost_columns.iter().all(|column| self.has_column(column, "session_v2")) {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone)]
struct RowData(BTreeMap<String, SqlValue>);

impl RowData {
    fn capture(row: &Row<'_>) -> rusqlite::Result<Self> {
        let statement = row.as_ref();
        let count = statement.column_count();
        let mut values = BTreeMap::new();
        for index in 0..count {
            let name = statement.column_name(index)?.to_string();
            let value: SqlValue = row.get(index)?;
            values.insert(name, value);
        }
        Ok(Self(values))
    }

    fn string(&self, name: &str) -> Option<String> {
        match self.0.get(name)? {
            SqlValue::Text(text) => Some(text.clone()),
            _ => None,
        }
    }

    fn i64(&self, name: &str) -> Option<i64> {
        match self.0.get(name)? {
            SqlValue::Integer(value) => Some(*value),
            SqlValue::Real(value) => Some(*value as i64),
            _ => None,
        }
    }

    fn f64(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            SqlValue::Integer(value) => Some(*value as f64),
            SqlValue::Real(value) => Some(*value),
            _ => None,
        }
    }
}

fn fetch_all<P: rusqlite::Params>(conn: &Connection, sql: &str, params: P) -> CoreResult<Vec<RowData>> {
    let mut stmt = conn.prepare(sql)?;
    let mapped = stmt.query_map(params, RowData::capture)?;
    let mut out = Vec::new();
    for row in mapped {
        out.push(row?);
    }
    Ok(out)
}

fn fetch_optional<P: rusqlite::Params>(conn: &Connection, sql: &str, params: P) -> CoreResult<Option<RowData>> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query(params)?;
    match rows.next()? {
        Some(row) => Ok(Some(RowData::capture(row)?)),
        None => Ok(None),
    }
}

pub fn profile(database: &Path) -> CoreResult<OpenCodeSchemaProfile> {
    let conn = open_read_only(database)?;
    let table_rows = fetch_all(&conn, "SELECT name FROM sqlite_master WHERE type = 'table'", params![])?;
    let mut tables = BTreeSet::new();
    let mut columns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in table_rows {
        let Some(name) = row.string("name") else { continue };
        if !RELEVANT_TABLES.contains(&name.as_str()) {
            continue;
        }
        let column_rows = fetch_all(&conn, &format!("PRAGMA table_info(\"{name}\")"), params![])?;
        let mut names = BTreeSet::new();
        for column in column_rows {
            if let Some(column_name) = column.string("name") {
                names.insert(column_name);
            }
        }
        columns.insert(name.clone(), names);
        tables.insert(name);
    }
    Ok(OpenCodeSchemaProfile { tables, columns })
}

pub fn quick_check(database: &Path) -> CoreResult<String> {
    let conn = open_read_only(database)?;
    let value: SqlValue = conn.query_row("PRAGMA quick_check(1)", params![], |row| row.get(0))?;
    Ok(match value {
        SqlValue::Text(text) => text,
        _ => "unknown".to_string(),
    })
}

fn select_columns(table: &str, wanted: &[&str], profile: &OpenCodeSchemaProfile) -> String {
    wanted
        .iter()
        .map(|column| {
            if profile.has_column(column, table) {
                format!("s.{column}")
            } else {
                format!("NULL AS {column}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn json_number(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        Value::Number((value as i64).into())
    } else {
        serde_json::Number::from_f64(value).map(Value::Number).unwrap_or(Value::Null)
    }
}

fn session_summary(row: &RowData, source: &str) -> Option<SessionSummary> {
    let id = row.string("id")?;
    if id.is_empty() {
        return None;
    }
    let directory = row.string("directory").unwrap_or_default();
    let project_path = if directory.is_empty() { "/".to_string() } else { directory };
    let mut metadata: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(text) = row.string("metadata") {
        match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(object)) => {
                for (key, value) in object {
                    metadata.insert(key, value);
                }
            }
            _ => {
                if !text.is_empty() {
                    metadata.insert("rawMetadata".into(), Value::String(text));
                }
            }
        }
    }
    metadata.insert("storageTable".into(), Value::String(source.to_string()));
    if let Some(value) = row.string("project_id") {
        metadata.insert("openCodeProjectId".into(), Value::String(value));
    }
    if let Some(value) = row.string("slug") {
        metadata.insert("slug".into(), Value::String(value));
    }
    if let Some(value) = row.string("version") {
        metadata.insert("openCodeVersion".into(), Value::String(value));
    }
    if let Some(value) = row.string("workspace_id") {
        metadata.insert("workspaceId".into(), Value::String(value));
    }
    if let Some(archived) = row.f64("time_archived") {
        metadata.insert("archivedAt".into(), json_number(archived));
    }

    let parent_id = row.string("parent_id");
    let is_subagent = metadata
        .get("is_subagent")
        .and_then(Value::as_bool)
        .unwrap_or(parent_id.is_some());
    let model_raw = row.string("model");
    let model = model_display_name(model_raw.as_deref());
    let title = row
        .string("title")
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "Untitled session".to_string());
    let parent_session_id = parent_id
        .as_ref()
        .map(|parent| SessionSummary::composite_id(AgentKind::OpenCode, parent));
    let subagent_type = row.string("agent").filter(|agent| !agent.is_empty());

    Some(SessionSummary {
        id: SessionSummary::composite_id(AgentKind::OpenCode, &id),
        agent: AgentKind::OpenCode,
        original_id: id,
        project_id: ProjectSummary::project_id(&project_path),
        project_path,
        parent_session_id,
        is_subagent,
        subagent_type,
        title,
        created_at: epoch_ms_to_datetime(row.f64("time_created")),
        updated_at: epoch_ms_to_datetime(row.f64("time_updated")),
        message_count: row.i64("message_count").unwrap_or(0).max(0) as usize,
        tool_call_count: row.i64("tool_count").unwrap_or(0).max(0) as usize,
        model,
        source_path: None,
        metadata,
        search_text: String::new(),
    })
}

fn v2_migration_cutoff(conn: &Connection, profile: &OpenCodeSchemaProfile) -> i64 {
    if !profile.has_kv() {
        return 0;
    }
    let created = if profile.has_column("time_created", "kv") { "COALESCE(time_created, 0)" } else { "0" };
    let updated = if profile.has_column("time_updated", "kv") { "COALESCE(time_updated, 0)" } else { "0" };
    let sql = format!(
        "SELECT value, MAX({created}, {updated}) AS ts FROM kv WHERE key = 'migration.v1-v2'"
    );
    let Ok(row) = fetch_optional(conn, &sql, params![]) else { return 0 };
    let Some(row) = row else { return 0 };
    let value = row.string("value").unwrap_or_default();
    let completed = serde_json::from_str::<Value>(&value)
        .ok()
        .and_then(|parsed| parsed.get("phase").and_then(Value::as_str).map(|phase| phase == "completed"))
        .unwrap_or(false);
    if !completed {
        return 0;
    }
    row.i64("ts").unwrap_or(0)
}

fn should_prefer_legacy_messages(
    conn: &Connection,
    session: &str,
    profile: &OpenCodeSchemaProfile,
) -> CoreResult<bool> {
    if !profile.has_legacy_messages() {
        return Ok(false);
    }
    let in_v2 = if profile.has_v2_sessions() {
        let row = fetch_optional(conn, "SELECT COUNT(*) AS n FROM session_v2 WHERE id = ?1", params![session])?;
        row.and_then(|row| row.i64("n")).unwrap_or(0) > 0
    } else {
        false
    };
    if !in_v2 {
        return Ok(true);
    }

    let v1 = if profile.has("part") {
        let sql = "SELECT MAX(ts) AS ts FROM (SELECT MAX(time_created) AS ts FROM message WHERE session_id = ?1 UNION ALL SELECT MAX(time_created) AS ts FROM part WHERE session_id = ?1)";
        fetch_optional(conn, sql, params![session])?.and_then(|row| row.i64("ts"))
    } else {
        fetch_optional(
            conn,
            "SELECT MAX(time_created) AS ts FROM message WHERE session_id = ?1",
            params![session],
        )?
        .and_then(|row| row.i64("ts"))
    };

    let v2 = if profile.has_v2_messages() {
        if profile.has_column("time_updated", "session_message") {
            let sql = "SELECT MAX(ts) AS ts FROM (SELECT MAX(time_updated) AS ts FROM session_message WHERE session_id = ?1 UNION ALL SELECT MAX(time_created) AS ts FROM session_message WHERE session_id = ?1)";
            fetch_optional(conn, sql, params![session])?.and_then(|row| row.i64("ts"))
        } else {
            fetch_optional(
                conn,
                "SELECT MAX(time_created) AS ts FROM session_message WHERE session_id = ?1",
                params![session],
            )?
            .and_then(|row| row.i64("ts"))
        }
    } else {
        None
    };

    Ok(match (v1, v2) {
        (Some(legacy), Some(current)) => legacy > current,
        (Some(_), None) => true,
        _ => false,
    })
}

pub fn sessions(database: &Path, profile: &OpenCodeSchemaProfile) -> CoreResult<Vec<SessionSummary>> {
    let conn = open_read_only(database)?;
    let mut result: Vec<SessionSummary> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if profile.has_v2_sessions() {
        let json_tool_expr = if profile.has_v2_messages() {
            "(SELECT COUNT(*) FROM session_message m, json_each(m.data, '$.content') j \
             WHERE m.session_id = s.id AND m.type = 'assistant' AND json_extract(j.value, '$.type') = 'tool')"
        } else {
            "0"
        };
        let tool_expr = if profile.has_v2_parts() {
            format!(
                "(CASE WHEN EXISTS(SELECT 1 FROM session_part p WHERE p.session_id = s.id) \
                 THEN (SELECT COUNT(*) FROM session_part p WHERE p.session_id = s.id AND p.type = 'tool') \
                 ELSE {json_tool_expr} END)"
            )
        } else {
            json_tool_expr.to_string()
        };
        let session_updated = if profile.has_column("time_updated", "session_v2") {
            "s.time_updated"
        } else {
            "0"
        };
        let message_updated = if profile.has_v2_messages() && profile.has_column("time_updated", "session_message") {
            "(SELECT MAX(m.time_updated) FROM session_message m WHERE m.session_id = s.id)".to_string()
        } else {
            "NULL".to_string()
        };
        let last_active = format!("MAX({session_updated}, COALESCE({message_updated}, {session_updated}))");
        let message_count_expr = if profile.has_v2_messages() {
            "(SELECT COUNT(*) FROM session_message m WHERE m.session_id = s.id AND m.type IN ('user', 'assistant', 'system', 'synthetic'))"
        } else {
            "0"
        };
        let select = select_columns(
            "session_v2",
            &[
                "id",
                "project_id",
                "parent_id",
                "title",
                "directory",
                "time_created",
                "time_updated",
                "metadata",
                "model",
                "agent",
                "time_archived",
                "slug",
                "version",
                "workspace_id",
            ],
            profile,
        );
        let sql = format!(
            "SELECT {select}, {last_active} AS last_active_at, {message_count_expr} AS message_count, {tool_expr} AS tool_count FROM session_v2 s"
        );
        let rows = fetch_all(&conn, &sql, params![])?;
        for row in rows {
            let Some(mut session) = session_summary(&row, "session_v2") else { continue };
            if let Some(last_active) = epoch_ms_to_datetime(row.f64("last_active_at")) {
                session.updated_at = Some(last_active);
            }
            seen.insert(row.string("id").unwrap_or_default());
            result.push(session);
        }
    }

    if profile.has_legacy_sessions() {
        let cutoff = v2_migration_cutoff(&conn, profile);
        let select = select_columns(
            "session",
            &[
                "id",
                "project_id",
                "parent_id",
                "title",
                "directory",
                "time_created",
                "time_updated",
                "metadata",
                "agent",
                "model",
                "slug",
                "version",
                "workspace_id",
            ],
            profile,
        );
        let message_count_expr = if profile.has("message") {
            "(SELECT COUNT(*) FROM message m WHERE m.session_id = s.id)"
        } else {
            "0"
        };
        let tool_count_expr = if profile.has("part") {
            "(SELECT COUNT(*) FROM part p WHERE p.session_id = s.id AND json_extract(p.data, '$.type') = 'tool')"
        } else {
            "0"
        };
        let sql = format!(
            "SELECT {select}, {message_count_expr} AS message_count, {tool_count_expr} AS tool_count FROM session s"
        );
        let rows = fetch_all(&conn, &sql, params![])?;
        for row in rows {
            let id = row.string("id").unwrap_or_default();
            let updated = row.i64("time_updated").unwrap_or(0);
            if seen.contains(&id) {
                if should_prefer_legacy_messages(&conn, &id, profile)? {
                    if let Some(index) = result.iter().position(|session| session.original_id == id) {
                        if let Some(legacy_updated) = epoch_ms_to_datetime(row.f64("time_updated")) {
                            let current = result[index].updated_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
                            if legacy_updated > current {
                                result[index].updated_at = Some(legacy_updated);
                            }
                        }
                        if let Some(count) = row.i64("message_count") {
                            result[index].message_count = count.max(0) as usize;
                        }
                        if let Some(count) = row.i64("tool_count") {
                            result[index].tool_call_count = count.max(0) as usize;
                        }
                        result[index].metadata.insert("storageTable".into(), Value::String("session".into()));
                    }
                }
                continue;
            }
            if cutoff > 0 && updated <= cutoff {
                continue;
            }
            if let Some(session) = session_summary(&row, "session") {
                result.push(session);
            }
        }
    }

    Ok(result)
}

pub fn search_excerpts(database: &Path, profile: &OpenCodeSchemaProfile) -> CoreResult<BTreeMap<String, String>> {
    let conn = open_read_only(database)?;
    let mut excerpts: BTreeMap<String, String> = BTreeMap::new();
    if profile.has_v2_messages() {
        let rows = fetch_all(
            &conn,
            "SELECT session_id AS sid, \
             substr(group_concat(substr(json_extract(data, '$.text'), 1, 1000), char(10)), 1, 12000) AS excerpt \
             FROM session_message \
             WHERE type = 'user' AND json_extract(data, '$.text') IS NOT NULL \
             GROUP BY session_id",
            params![],
        )?;
        for row in rows {
            let id = row.string("sid").unwrap_or_default();
            excerpts.insert(id, row.string("excerpt").unwrap_or_default());
        }
    }
    if profile.has_legacy_messages() {
        let rows = fetch_all(
            &conn,
            "SELECT session_id AS sid, \
             substr(group_concat(substr(json_extract(data, '$.text'), 1, 1000), char(10)), 1, 12000) AS excerpt \
             FROM part \
             WHERE json_extract(data, '$.type') = 'text' AND json_extract(data, '$.text') IS NOT NULL \
             GROUP BY session_id",
            params![],
        )?;
        for row in rows {
            let id = row.string("sid").unwrap_or_default();
            if !excerpts.contains_key(&id) {
                excerpts.insert(id, row.string("excerpt").unwrap_or_default());
            }
        }
    }
    Ok(excerpts)
}

pub fn origin_map(database: &Path, profile: &OpenCodeSchemaProfile) -> CoreResult<Vec<OriginRecord>> {
    let conn = open_read_only(database)?;
    let mut records: Vec<OriginRecord> = Vec::new();
    for table in ["session_v2", "session"] {
        if !profile.has(table) {
            continue;
        }
        let sql = if profile.has_column("metadata", table) {
            format!("SELECT id, parent_id, title, metadata FROM {table}")
        } else {
            format!("SELECT id, parent_id, title, NULL AS metadata FROM {table}")
        };
        let rows = fetch_all(&conn, &sql, params![])?;
        for row in rows {
            let metadata_text = row.string("metadata");
            let Some(parsed) = parse_origin_json(metadata_text.as_deref()) else { continue };
            records.push(OriginRecord {
                target_session_id: row.string("id").unwrap_or_default(),
                origin_agent: parsed.agent,
                origin_id: parsed.id,
                origin_parent_id: parsed.parent_id,
                parent_target_session_id: row.string("parent_id"),
                title: row.string("title").unwrap_or_default(),
            });
        }
    }
    Ok(records)
}

pub fn destination_counts(
    database: &Path,
    profile: &OpenCodeSchemaProfile,
    session_id: &str,
) -> CoreResult<DestinationCounts> {
    let conn = open_read_only(database)?;
    if profile.has_v2_messages() {
        let count = fetch_optional(
            &conn,
            "SELECT COUNT(*) AS n FROM session_message WHERE session_id = ?1",
            params![session_id],
        )?
        .and_then(|row| row.i64("n"))
        .unwrap_or(0);
        if count > 0 {
            let users = fetch_optional(
                &conn,
                "SELECT COUNT(*) AS n FROM session_message WHERE session_id = ?1 AND type = 'user'",
                params![session_id],
            )?
            .and_then(|row| row.i64("n"))
            .unwrap_or(0);
            let tools = if profile.has_v2_parts() {
                fetch_optional(
                    &conn,
                    "SELECT COUNT(*) AS n FROM session_part WHERE session_id = ?1 AND type = 'tool'",
                    params![session_id],
                )?
                .and_then(|row| row.i64("n"))
                .unwrap_or(0)
            } else {
                0
            };
            return Ok(DestinationCounts {
                messages: count.max(0) as usize,
                user_prompts: users.max(0) as usize,
                tool_calls: tools.max(0) as usize,
            });
        }
    }

    let messages = if profile.has("message") {
        fetch_optional(
            &conn,
            "SELECT COUNT(*) AS n FROM message WHERE session_id = ?1",
            params![session_id],
        )?
        .and_then(|row| row.i64("n"))
        .unwrap_or(0)
    } else {
        0
    };
    let users = if profile.has("message") {
        fetch_optional(
            &conn,
            "SELECT COUNT(*) AS n FROM message WHERE session_id = ?1 AND json_extract(data, '$.role') = 'user'",
            params![session_id],
        )?
        .and_then(|row| row.i64("n"))
        .unwrap_or(0)
    } else {
        0
    };
    let tools = if profile.has("part") {
        fetch_optional(
            &conn,
            "SELECT COUNT(*) AS n FROM part WHERE session_id = ?1 AND json_extract(data, '$.type') = 'tool'",
            params![session_id],
        )?
        .and_then(|row| row.i64("n"))
        .unwrap_or(0)
    } else {
        0
    };
    Ok(DestinationCounts {
        messages: messages.max(0) as usize,
        user_prompts: users.max(0) as usize,
        tool_calls: tools.max(0) as usize,
    })
}

pub fn session_ids(database: &Path, profile: &OpenCodeSchemaProfile) -> CoreResult<BTreeSet<String>> {
    let conn = open_read_only(database)?;
    let mut ids: BTreeSet<String> = BTreeSet::new();
    for table in ["session_v2", "session"] {
        if !profile.has(table) {
            continue;
        }
        let rows = fetch_all(&conn, &format!("SELECT id FROM {table}"), params![])?;
        for row in rows {
            if let Some(id) = row.string("id") {
                ids.insert(id);
            }
        }
    }
    Ok(ids)
}

pub fn state_signature(database: &Path, profile: &OpenCodeSchemaProfile) -> CoreResult<String> {
    let conn = open_read_only(database)?;
    let mut pieces: Vec<String> = Vec::new();
    for table in ["session_v2", "session", "message", "part", "session_message", "session_part"] {
        if !profile.has(table) {
            continue;
        }
        let updated = if profile.has_column("time_updated", table) { "MAX(time_updated)" } else { "0" };
        let sql = format!("SELECT COUNT(*) AS n, {updated} AS latest FROM {table}");
        let row = fetch_optional(&conn, &sql, params![])?;
        let count = row.as_ref().and_then(|row| row.i64("n")).unwrap_or(0);
        let latest = row.as_ref().and_then(|row| row.i64("latest")).unwrap_or(0);
        pieces.push(format!("{table}:{count}:{latest}"));
    }
    Ok(crate::util::sha256_string(&pieces.join("|")))
}

pub fn project_ids(database: &Path) -> CoreResult<BTreeSet<String>> {
    let profile = profile(database)?;
    if !profile.has("project") {
        return Ok(BTreeSet::new());
    }
    let conn = open_read_only(database)?;
    let rows = fetch_all(&conn, "SELECT id FROM project", params![])?;
    let mut ids = BTreeSet::new();
    for row in rows {
        if let Some(id) = row.string("id") {
            ids.insert(id);
        }
    }
    Ok(ids)
}

fn parse_message_data(text: Option<String>, ordinal: usize, issues: &mut Vec<SourceIssue>) -> Value {
    match text {
        None => Value::Null,
        Some(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) => value,
            Err(error) => {
                issues.push(SourceIssue::new(
                    "malformed-json",
                    format!("Could not parse message data: {error}"),
                    Some(ordinal as u64),
                    Some(truncate_chars(&text, 200)),
                ));
                Value::Null
            }
        },
    }
}

fn collect_part_issues(message: &Message, issues: &mut Vec<SourceIssue>) {
    for part in &message.content_parts {
        if let ContentPart::Unknown { kind, raw } = part {
            issues.push(SourceIssue::new(
                "unknown-part",
                format!("Unsupported content part type \"{kind}\"."),
                Some(message.ordinal as u64),
                Some(truncate_chars(&raw.to_string(), 200)),
            ));
        }
    }
}

fn parse_limit_offset(limit: usize, offset: usize) -> (i64, i64) {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX).saturating_add(1);
    let offset = i64::try_from(offset).unwrap_or(i64::MAX);
    (limit, offset)
}

fn v2_messages(
    conn: &Connection,
    session: &str,
    offset: usize,
    limit: usize,
    profile: &OpenCodeSchemaProfile,
) -> CoreResult<MessagePage> {
    let (fetch_limit, offset_i64) = parse_limit_offset(limit, offset);
    let rows = fetch_all(
        conn,
        "SELECT id, type, seq, time_created, data FROM session_message \
         WHERE session_id = ?1 ORDER BY seq, rowid LIMIT ?2 OFFSET ?3",
        params![session, fetch_limit, offset_i64],
    )?;
    let has_more = rows.len() > limit;
    let mut split_parts: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    if profile.has_v2_parts() {
        let part_rows = fetch_all(
            conn,
            "SELECT message_id, type, data FROM session_part \
             WHERE session_id = ?1 ORDER BY message_id, ordinal",
            params![session],
        )?;
        for row in part_rows {
            let message_id = row.string("message_id").unwrap_or_default();
            let part_type = row.string("type").unwrap_or_default();
            let mut data = match row.string("data") {
                Some(text) => match serde_json::from_str::<Value>(&text) {
                    Ok(value) => value,
                    Err(error) => {
                        issues.push(SourceIssue::new(
                            "malformed-json",
                            format!("Could not parse session part data: {error}"),
                            None,
                            Some(truncate_chars(&text, 200)),
                        ));
                        Value::Object(Map::new())
                    }
                },
                None => Value::Object(Map::new()),
            };
            if let Some(object) = data.as_object_mut() {
                if !part_type.is_empty() {
                    object.insert("type".into(), Value::String(part_type));
                }
            }
            split_parts.entry(message_id).or_default().push(data);
        }
    }

    let mut messages: Vec<Message> = Vec::new();
    for row in rows.into_iter().take(limit) {
        let id = row.string("id").unwrap_or_default();
        let message_type = row.string("type").unwrap_or_else(|| "unknown".to_string());
        let seq = row.i64("seq").unwrap_or(0).max(0) as usize;
        let created = row.f64("time_created");
        let data = parse_message_data(row.string("data"), seq, &mut issues);
        let message = mapper::v2_message(
            id.clone(),
            session.to_string(),
            seq,
            &message_type,
            epoch_ms_to_datetime(created),
            data,
            split_parts.get(&id).map(Vec::as_slice).unwrap_or(&[]),
        );
        collect_part_issues(&message, &mut issues);
        messages.push(message);
    }
    Ok(MessagePage {
        messages,
        next_offset: has_more.then(|| offset.saturating_add(limit)),
        issues,
    })
}

fn legacy_messages(
    conn: &Connection,
    session: &str,
    offset: usize,
    limit: usize,
) -> CoreResult<MessagePage> {
    let (fetch_limit, offset_i64) = parse_limit_offset(limit, offset);
    let rows = fetch_all(
        conn,
        "SELECT id, time_created, data FROM message \
         WHERE session_id = ?1 ORDER BY time_created, id LIMIT ?2 OFFSET ?3",
        params![session, fetch_limit, offset_i64],
    )?;
    let has_more = rows.len() > limit;
    let mut messages: Vec<Message> = Vec::new();
    let mut issues: Vec<SourceIssue> = Vec::new();
    for (position, row) in rows.into_iter().take(limit).enumerate() {
        let id = row.string("id").unwrap_or_default();
        let created = row.f64("time_created");
        let data = parse_message_data(row.string("data"), offset + position, &mut issues);
        let part_rows = fetch_all(
            conn,
            "SELECT data FROM part WHERE message_id = ?1 ORDER BY time_created, id",
            params![id],
        )?;
        let parts: Vec<Value> = part_rows
            .into_iter()
            .map(|part_row| match part_row.string("data") {
                Some(text) => match serde_json::from_str::<Value>(&text) {
                    Ok(value) => value,
                    Err(error) => {
                        issues.push(SourceIssue::new(
                            "malformed-json",
                            format!("Could not parse part data: {error}"),
                            Some((offset + position) as u64),
                            Some(truncate_chars(&text, 200)),
                        ));
                        Value::Null
                    }
                },
                None => Value::Null,
            })
            .collect();
        let message = mapper::legacy_message(
            id,
            session.to_string(),
            offset + position,
            epoch_ms_to_datetime(created),
            data,
            &parts,
        );
        collect_part_issues(&message, &mut issues);
        messages.push(message);
    }
    Ok(MessagePage {
        messages,
        next_offset: has_more.then(|| offset.saturating_add(limit)),
        issues,
    })
}

pub fn messages(
    database: &Path,
    session_original_id: &str,
    profile: &OpenCodeSchemaProfile,
    offset: usize,
    limit: usize,
) -> CoreResult<MessagePage> {
    let conn = open_read_only(database)?;
    let prefer_legacy = should_prefer_legacy_messages(&conn, session_original_id, profile)?;
    if prefer_legacy && profile.has_legacy_messages() {
        return legacy_messages(&conn, session_original_id, offset, limit);
    }
    if profile.has_v2_messages() {
        let count = fetch_optional(
            &conn,
            "SELECT COUNT(*) AS n FROM session_message WHERE session_id = ?1",
            params![session_original_id],
        )?
        .and_then(|row| row.i64("n"))
        .unwrap_or(0);
        if count > 0 {
            return v2_messages(&conn, session_original_id, offset, limit, profile);
        }
    }
    if profile.has_legacy_messages() {
        return legacy_messages(&conn, session_original_id, offset, limit);
    }
    Ok(MessagePage { messages: Vec::new(), next_offset: None, issues: Vec::new() })
}
