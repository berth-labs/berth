use crate::agents::{CoreError, CoreResult};
use crate::environment::{AppPaths, HostEnvironment};
use crate::models::*;
use crate::util::{db_datetime, db_format, parse_datetime, parse_db_datetime};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub struct AppDatabase {
    conn: Arc<Mutex<Connection>>,
    in_memory: bool,
}

impl Clone for AppDatabase {
    fn clone(&self) -> Self {
        Self { conn: self.conn.clone(), in_memory: self.in_memory }
    }
}

impl AppDatabase {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        let db = Self { conn: Arc::new(Mutex::new(conn)), in_memory: false };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let db = Self { conn: Arc::new(Mutex::new(conn)), in_memory: true };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_for_paths(paths: &AppPaths) -> CoreResult<Self> {
        paths.ensure_root()?;
        Self::open(&paths.index_database())
    }

    pub fn in_memory_flag(&self) -> bool {
        self.in_memory
    }

    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> CoreResult<T>) -> CoreResult<T> {
        let guard = self.conn.lock().map_err(|_| CoreError::msg("database lock poisoned"))?;
        f(&guard)
    }

    pub fn with_tx<T>(&self, f: impl FnOnce(&Transaction<'_>) -> CoreResult<T>) -> CoreResult<T> {
        let mut guard = self.conn.lock().map_err(|_| CoreError::msg("database lock poisoned"))?;
        let tx = guard.transaction()?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    fn migrate(&self) -> CoreResult<()> {
        self.with_conn(|conn| {
            conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS installation (
                    agent TEXT PRIMARY KEY NOT NULL,
                    json TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS project (
                    id TEXT PRIMARY KEY NOT NULL,
                    agent TEXT NOT NULL,
                    path TEXT NOT NULL,
                    name TEXT NOT NULL,
                    sessionCount INTEGER NOT NULL,
                    subagentCount INTEGER NOT NULL,
                    lastActivityAt DATETIME,
                    pathIsInferred BOOLEAN NOT NULL
                );
                CREATE TABLE IF NOT EXISTS session (
                    id TEXT PRIMARY KEY NOT NULL,
                    agent TEXT NOT NULL,
                    originalId TEXT NOT NULL,
                    projectId TEXT NOT NULL,
                    projectPath TEXT NOT NULL,
                    parentSessionId TEXT,
                    isSubagent BOOLEAN NOT NULL,
                    subagentType TEXT,
                    title TEXT NOT NULL,
                    createdAt DATETIME,
                    updatedAt DATETIME,
                    messageCount INTEGER NOT NULL,
                    toolCallCount INTEGER NOT NULL,
                    model TEXT,
                    sourcePath TEXT,
                    metadataJSON TEXT NOT NULL,
                    indexedAt DATETIME NOT NULL
                );
                CREATE TABLE IF NOT EXISTS source_state (
                    sourcePath TEXT PRIMARY KEY NOT NULL,
                    agent TEXT NOT NULL,
                    sessionId TEXT NOT NULL,
                    size INTEGER NOT NULL,
                    modifiedAt DATETIME NOT NULL,
                    headDigest TEXT NOT NULL,
                    offset INTEGER NOT NULL,
                    stateJSON TEXT NOT NULL
                );
                CREATE VIRTUAL TABLE IF NOT EXISTS session_search USING fts5(
                    sessionId UNINDEXED, title, projectPath, body,
                    tokenize = 'unicode61 remove_diacritics 2'
                );
                CREATE TABLE IF NOT EXISTS migration_job (
                    id TEXT PRIMARY KEY NOT NULL,
                    createdAt DATETIME NOT NULL,
                    finishedAt DATETIME,
                    status TEXT NOT NULL,
                    selectionJSON TEXT NOT NULL,
                    planId TEXT NOT NULL,
                    sessionCount INTEGER NOT NULL,
                    writerVersion TEXT,
                    exitCode INTEGER,
                    operation TEXT NOT NULL,
                    stdoutExcerpt TEXT NOT NULL,
                    stderrExcerpt TEXT NOT NULL,
                    backupId TEXT,
                    summary TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS session_mapping (
                    id TEXT PRIMARY KEY NOT NULL,
                    jobId TEXT NOT NULL REFERENCES migration_job(id) ON DELETE CASCADE,
                    sourceAgent TEXT NOT NULL,
                    sourceSessionId TEXT NOT NULL,
                    targetAgent TEXT NOT NULL,
                    targetSessionId TEXT,
                    status TEXT NOT NULL,
                    verifiedAt DATETIME
                );
                CREATE TABLE IF NOT EXISTS backup_record (
                    id TEXT PRIMARY KEY NOT NULL,
                    createdAt DATETIME NOT NULL,
                    originalPath TEXT NOT NULL,
                    backupPath TEXT NOT NULL,
                    sizeBytes INTEGER NOT NULL,
                    sha256 TEXT NOT NULL,
                    integrityResult TEXT NOT NULL,
                    sessionCount INTEGER NOT NULL,
                    messageCount INTEGER NOT NULL,
                    jobId TEXT,
                    restoredAt DATETIME
                );
                CREATE TABLE IF NOT EXISTS validation_result (
                    id TEXT PRIMARY KEY NOT NULL,
                    jobId TEXT NOT NULL REFERENCES migration_job(id) ON DELETE CASCADE,
                    "check" TEXT NOT NULL,
                    severity TEXT NOT NULL,
                    passed BOOLEAN NOT NULL,
                    detail TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS preference (
                    key TEXT PRIMARY KEY NOT NULL,
                    value TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS mcp_server (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL UNIQUE,
                    transport TEXT NOT NULL,
                    command TEXT,
                    url TEXT,
                    configJSON TEXT NOT NULL,
                    enabledJSON TEXT NOT NULL
                );
                CREATE TABLE IF NOT EXISTS skill (
                    id TEXT PRIMARY KEY NOT NULL,
                    name TEXT NOT NULL UNIQUE,
                    version TEXT NOT NULL,
                    enabledJSON TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_session_agent ON session(agent);
                CREATE INDEX IF NOT EXISTS idx_session_project ON session(projectId);
                CREATE INDEX IF NOT EXISTS idx_session_updated ON session(updatedAt);
                CREATE INDEX IF NOT EXISTS idx_session_parent ON session(parentSessionId);
                CREATE INDEX IF NOT EXISTS idx_source_state_agent ON source_state(agent);
                "#,
            )?;
            Ok(())
        })
    }

    // MARK: - Preferences

    pub fn load_preferences(&self) -> CoreResult<AppPreferences> {
        self.with_conn(|conn| {
            let text: Option<String> = conn
                .query_row("SELECT value FROM preference WHERE key = 'app'", [], |r| r.get(0))
                .optional()?;
            Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
        })
    }

    pub fn save_preferences(&self, prefs: &AppPreferences) -> CoreResult<()> {
        let text = serde_json::to_string(prefs)?;
        self.with_conn(|conn| {
            conn.execute("INSERT OR REPLACE INTO preference (key, value) VALUES ('app', ?1)", params![text])?;
            Ok(())
        })
    }

    // MARK: - Installations / sessions

    pub fn save_installations(&self, installations: &[AgentInstallation]) -> CoreResult<()> {
        self.with_tx(|tx| {
            for installation in installations {
                let json = serde_json::to_string(installation)?;
                tx.execute(
                    "INSERT OR REPLACE INTO installation (agent, json) VALUES (?1, ?2)",
                    params![installation.agent.raw(), json],
                )?;
            }
            Ok(())
        })
    }

    pub fn installations(&self) -> CoreResult<Vec<AgentInstallation>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT json FROM installation ORDER BY agent")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for row in rows {
                let text = row?;
                if let Ok(parsed) = serde_json::from_str::<AgentInstallation>(&text) {
                    out.push(parsed);
                }
            }
            Ok(out)
        })
    }

    pub fn replace_index(
        &self,
        agent: AgentKind,
        sessions: &[SessionSummary],
        source_states: &[SourceScanState],
        indexed_at: DateTime<Utc>,
    ) -> CoreResult<()> {
        let encoder_date = db_format(&indexed_at);
        self.with_tx(|tx| {
            tx.execute("DELETE FROM session_search WHERE sessionId IN (SELECT id FROM session WHERE agent = ?1)", params![agent.raw()])?;
            tx.execute("DELETE FROM session WHERE agent = ?1", params![agent.raw()])?;
            tx.execute("DELETE FROM source_state WHERE agent = ?1", params![agent.raw()])?;
            for s in sessions {
                let metadata = serde_json::to_string(&s.metadata)?;
                tx.execute(
                    "INSERT INTO session (id, agent, originalId, projectId, projectPath, parentSessionId, isSubagent, subagentType, title, createdAt, updatedAt, messageCount, toolCallCount, model, sourcePath, metadataJSON, indexedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
                    params![
                        s.id,
                        s.agent.raw(),
                        s.original_id,
                        s.project_id,
                        s.project_path,
                        s.parent_session_id,
                        s.is_subagent as i64,
                        s.subagent_type,
                        s.title,
                        db_datetime(&s.created_at),
                        db_datetime(&s.updated_at),
                        s.message_count as i64,
                        s.tool_call_count as i64,
                        s.model,
                        s.source_path,
                        metadata,
                        encoder_date,
                    ],
                )?;
                tx.execute(
                    "INSERT INTO session_search (sessionId, title, projectPath, body) VALUES (?1, ?2, ?3, ?4)",
                    params![s.id, s.title, s.project_path, s.search_text],
                )?;
            }
            for state in source_states {
                tx.execute(
                    "INSERT OR REPLACE INTO source_state (sourcePath, agent, sessionId, size, modifiedAt, headDigest, offset, stateJSON) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        state.source_path,
                        agent.raw(),
                        state.session_id,
                        state.size,
                        db_format(&state.modified_at),
                        state.head_digest,
                        state.offset as i64,
                        state.state_json,
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn source_states(&self, agent: AgentKind) -> CoreResult<Vec<SourceScanState>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT sourcePath, sessionId, size, modifiedAt, headDigest, offset, stateJSON FROM source_state WHERE agent = ?1")?;
            let rows = stmt.query_map(params![agent.raw()], |r| {
                let modified: String = r.get(3)?;
                Ok(SourceScanState {
                    source_path: r.get(0)?,
                    session_id: r.get(1)?,
                    size: r.get(2)?,
                    modified_at: parse_datetime(&modified).unwrap_or_else(Utc::now),
                    head_digest: r.get(4)?,
                    offset: r.get::<_, i64>(5)? as u64,
                    state_json: r.get(6)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn query_sessions(&self, query: &SessionQuery) -> CoreResult<Vec<SessionSummary>> {
        self.with_conn(|conn| {
            let mut clauses: Vec<String> = Vec::new();
            let mut args: Vec<String> = Vec::new();
            if let Some(agent) = query.agent {
                clauses.push("agent = ?".into());
                args.push(agent.raw().into());
            }
            if let Some(project) = &query.project_id {
                clauses.push("projectId = ?".into());
                args.push(project.clone());
            }
            if !query.include_subagents {
                clauses.push("isSubagent = 0".into());
            }
            if let Some(match_expr) = fts_query(&query.text) {
                clauses.push("id IN (SELECT sessionId FROM session_search WHERE session_search MATCH ?)".into());
                args.push(match_expr);
            }
            let where_sql = if clauses.is_empty() { String::new() } else { format!("WHERE {}", clauses.join(" AND ")) };
            let order = match query.sort {
                SessionSort::RecentActivity => "updatedAt DESC, id",
                SessionSort::Title => "title COLLATE NOCASE, id",
                SessionSort::Messages => "messageCount DESC, id",
            };
            let sql = format!("SELECT * FROM session {where_sql} ORDER BY {order} LIMIT ?");
            args.push(query.limit.to_string());
            let mut stmt = conn.prepare(&sql)?;
            let params_vec: Vec<&dyn rusqlite::ToSql> = args.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            let rows = stmt.query_map(params_vec.as_slice(), session_from_row)?;
            let mut out = Vec::new();
            for row in rows {
                if let Some(session) = row? {
                    out.push(session);
                }
            }
            Ok(out)
        })
    }

    pub fn session(&self, id: &str) -> CoreResult<Option<SessionSummary>> {
        self.with_conn(|conn| {
            let result = conn
                .query_row("SELECT * FROM session WHERE id = ?1", params![id], session_from_row)
                .optional()?;
            Ok(result.flatten())
        })
    }

    pub fn children_of(&self, session_id: &str) -> CoreResult<Vec<SessionSummary>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT * FROM session WHERE parentSessionId = ?1 ORDER BY createdAt, id")?;
            let rows = stmt.query_map(params![session_id], session_from_row)?;
            let mut out = Vec::new();
            for row in rows {
                if let Some(session) = row? {
                    out.push(session);
                }
            }
            Ok(out)
        })
    }

    pub fn projects(&self, agent: Option<AgentKind>) -> CoreResult<Vec<ProjectSummary>> {
        self.with_conn(|conn| {
            let (filter, args): (&str, Vec<String>) = match agent {
                Some(a) => ("WHERE agent = ?", vec![a.raw().to_string()]),
                None => ("", vec![]),
            };
            let sql = format!(
                "SELECT projectId, projectPath, MAX(updatedAt) AS lastActivity, \
                 SUM(CASE WHEN isSubagent = 0 THEN 1 ELSE 0 END) AS mainCount, \
                 SUM(CASE WHEN isSubagent = 1 THEN 1 ELSE 0 END) AS subCount, \
                 MAX(json_extract(metadataJSON, '$.projectPathInferred')) AS inferred, \
                 GROUP_CONCAT(DISTINCT agent) AS agents \
                 FROM session {filter} GROUP BY projectId ORDER BY lastActivity DESC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let params_vec: Vec<&dyn rusqlite::ToSql> = args.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
            let rows = stmt.query_map(params_vec.as_slice(), |row| {
                let path: String = row.get("projectPath")?;
                let agent_names: String = row.get::<_, Option<String>>("agents")?.unwrap_or_default();
                let agents: Vec<AgentKind> = agent_names.split(',').filter_map(AgentKind::from_raw).collect();
                let inferred: Option<i64> = row.get("inferred")?;
                let last: Option<String> = row.get("lastActivity")?;
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                Ok(ProjectSummary {
                    id: row.get("projectId")?,
                    agent: agents.first().copied().unwrap_or(AgentKind::ClaudeCode),
                    path,
                    name,
                    session_count: row.get::<_, i64>("mainCount")? as usize,
                    subagent_count: row.get::<_, i64>("subCount")? as usize,
                    last_activity_at: parse_db_datetime(last),
                    path_is_inferred: inferred.unwrap_or(0) == 1,
                    agents,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn counts(&self) -> CoreResult<IndexCounts> {
        self.with_conn(|conn| {
            let total: i64 = conn.query_row("SELECT COUNT(*) FROM session", [], |r| r.get(0))?;
            let subagents: i64 = conn.query_row("SELECT COUNT(*) FROM session WHERE isSubagent = 1", [], |r| r.get(0))?;
            let projects: i64 = conn.query_row("SELECT COUNT(DISTINCT projectId) FROM session", [], |r| r.get(0))?;
            let mut by_agent = BTreeMap::new();
            let mut stmt = conn.prepare("SELECT agent, COUNT(*) FROM session GROUP BY agent")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (name, n) = row?;
                if let Some(agent) = AgentKind::from_raw(&name) {
                    by_agent.insert(agent, n as usize);
                }
            }
            Ok(IndexCounts {
                sessions: total as usize,
                main_sessions: (total - subagents) as usize,
                subagents: subagents as usize,
                projects: projects as usize,
                sessions_by_agent: by_agent,
            })
        })
    }

    #[allow(dead_code)]
    pub fn with_conn_mut(&self) -> CoreResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| CoreError::msg("database lock poisoned"))
    }
}

pub fn fts_query(text: &str) -> Option<String> {
    let tokens: Vec<String> = text
        .split_whitespace()
        .map(|token| format!("\"{}\"*", token.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() { None } else { Some(tokens.join(" ")) }
}

fn session_from_row(row: &Row<'_>) -> rusqlite::Result<Option<SessionSummary>> {
    let agent_raw: String = row.get("agent")?;
    let Some(agent) = AgentKind::from_raw(&agent_raw) else { return Ok(None) };
    let metadata_text: String = row.get("metadataJSON")?;
    let metadata: BTreeMap<String, serde_json::Value> = serde_json::from_str(&metadata_text).unwrap_or_default();
    let created: Option<String> = row.get("createdAt")?;
    let updated: Option<String> = row.get("updatedAt")?;
    Ok(Some(SessionSummary {
        id: row.get("id")?,
        agent,
        original_id: row.get("originalId")?,
        project_id: row.get("projectId")?,
        project_path: row.get("projectPath")?,
        parent_session_id: row.get("parentSessionId")?,
        is_subagent: row.get::<_, i64>("isSubagent")? != 0,
        subagent_type: row.get("subagentType")?,
        title: row.get("title")?,
        created_at: parse_db_datetime(created),
        updated_at: parse_db_datetime(updated),
        message_count: row.get::<_, i64>("messageCount")? as usize,
        tool_call_count: row.get::<_, i64>("toolCallCount")? as usize,
        model: row.get("model")?,
        source_path: row.get("sourcePath")?,
        metadata,
        search_text: String::new(),
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSort {
    RecentActivity,
    Title,
    Messages,
}

impl Default for SessionSort {
    fn default() -> Self {
        SessionSort::RecentActivity
    }
}

#[derive(Debug, Clone)]
pub struct SessionQuery {
    pub agent: Option<AgentKind>,
    pub project_id: Option<String>,
    pub text: String,
    pub include_subagents: bool,
    pub sort: SessionSort,
    pub limit: usize,
}

impl Default for SessionQuery {
    fn default() -> Self {
        Self {
            agent: None,
            project_id: None,
            text: String::new(),
            include_subagents: true,
            sort: SessionSort::RecentActivity,
            limit: 2000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IndexCounts {
    pub sessions: usize,
    pub main_sessions: usize,
    pub subagents: usize,
    pub projects: usize,
    pub sessions_by_agent: BTreeMap<AgentKind, usize>,
}

pub struct PreferenceStore {
    db: AppDatabase,
}

impl PreferenceStore {
    pub fn new(db: AppDatabase) -> Self {
        Self { db }
    }
    pub fn load(&self) -> CoreResult<AppPreferences> {
        self.db.load_preferences()
    }
    pub fn save(&self, prefs: &AppPreferences) -> CoreResult<()> {
        self.db.save_preferences(prefs)
    }
}

/// Opens SQLite read-only with a query_only fallback for WAL databases without -shm.
pub fn open_read_only(path: &Path) -> CoreResult<Connection> {
    match Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX) {
        Ok(conn) => {
            conn.pragma_update(None, "query_only", "ON")?;
            Ok(conn)
        }
        Err(_) => {
            let conn = Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            conn.pragma_update(None, "query_only", "ON")?;
            Ok(conn)
        }
    }
}

pub fn app_environment_paths(env: &HostEnvironment) -> AppPaths {
    AppPaths::standard(env)
}
