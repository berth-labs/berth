use crate::agents::CoreResult;
use crate::db::AppDatabase;
use crate::models::*;
use crate::util::{db_datetime, db_format, parse_db_datetime, parse_datetime};
use chrono::Utc;
use rusqlite::{params, Row};

/// Persistence for migration history: jobs, source-to-target mappings, validation results,
/// and backup records.
#[derive(Clone)]
pub struct MigrationRepository {
    database: AppDatabase,
}

impl MigrationRepository {
    pub fn new(database: AppDatabase) -> Self {
        Self { database }
    }

    pub fn database(&self) -> AppDatabase {
        self.database.clone()
    }

    pub fn save_job(&self, job: &MigrationJob) -> CoreResult<()> {
        let selection = serde_json::to_string(&job.selection)?;
        let created_at = db_format(&job.created_at);
        let finished_at = db_datetime(&job.finished_at);
        self.database.with_conn(|conn| {
            // An upsert, not INSERT OR REPLACE: REPLACE deletes the row first, and the foreign keys from
            // session_mapping and validation_result would cascade-delete the job's history.
            conn.execute(
                r#"
                INSERT INTO migration_job (
                    id, createdAt, finishedAt, status, selectionJSON, planId, sessionCount, writerVersion,
                    operation, stdoutExcerpt, stderrExcerpt, backupId, summary
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                ON CONFLICT(id) DO UPDATE SET
                    finishedAt = excluded.finishedAt, status = excluded.status, writerVersion = excluded.writerVersion,
                    operation = excluded.operation, stdoutExcerpt = excluded.stdoutExcerpt,
                    stderrExcerpt = excluded.stderrExcerpt, backupId = excluded.backupId, summary = excluded.summary
                "#,
                params![
                    job.id,
                    created_at,
                    finished_at,
                    status_raw(job.status),
                    selection,
                    job.plan_id,
                    job.session_count as i64,
                    job.writer_version,
                    job.operation,
                    job.stdout_excerpt,
                    job.stderr_excerpt,
                    job.backup_id,
                    job.summary,
                ],
            )?;
            Ok(())
        })
    }

    pub fn job_count(&self) -> CoreResult<usize> {
        self.database.with_conn(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM migration_job", [], |row| row.get(0))?;
            Ok(count.max(0) as usize)
        })
    }

    /// Number of recorded backups and their combined size, without a row limit.
    pub fn backup_totals(&self) -> CoreResult<(usize, i64)> {
        self.database.with_conn(|conn| {
            let (count, size): (i64, i64) = conn.query_row(
                "SELECT COUNT(*) AS n, COALESCE(SUM(sizeBytes), 0) AS size FROM backup_record",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok((count.max(0) as usize, size))
        })
    }

    pub fn jobs(&self, limit: usize) -> CoreResult<Vec<MigrationJob>> {
        self.database.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT * FROM migration_job ORDER BY createdAt DESC LIMIT ?1")?;
            let rows = stmt.query_map(params![limit as i64], |row| Ok(job_from_row(row)))?;
            let mut out = Vec::new();
            for row in rows {
                if let Some(job) = row? {
                    out.push(job);
                }
            }
            Ok(out)
        })
    }

    pub fn save_mappings(&self, mappings: &[SessionMapping]) -> CoreResult<()> {
        self.database.with_tx(|tx| {
            for mapping in mappings {
                tx.execute(
                    r#"
                    INSERT OR REPLACE INTO session_mapping (
                        id, jobId, sourceAgent, sourceSessionId, targetAgent, targetSessionId, status, verifiedAt
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                    "#,
                    params![
                        mapping.id,
                        mapping.job_id,
                        mapping.source_agent.raw(),
                        mapping.source_session_id,
                        mapping.target_agent.raw(),
                        mapping.target_session_id,
                        mapping_status_raw(mapping.status),
                        db_datetime(&mapping.verified_at),
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn mappings(&self, job_id: &str) -> CoreResult<Vec<SessionMapping>> {
        self.database.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT * FROM session_mapping WHERE jobId = ?1 ORDER BY sourceSessionId",
            )?;
            let rows = stmt.query_map(params![job_id], |row| Ok(mapping_from_row(row)))?;
            let mut out = Vec::new();
            for row in rows {
                if let Some(mapping) = row? {
                    out.push(mapping);
                }
            }
            Ok(out)
        })
    }

    /// The most recent verified target for a source session, if any job has produced one.
    pub fn latest_verified_mapping(
        &self,
        source_session_id: &str,
        target_agent: AgentKind,
    ) -> CoreResult<Option<SessionMapping>> {
        self.database.with_conn(|conn| {
            let mut stmt = conn.prepare(
                r#"
                SELECT * FROM session_mapping
                WHERE sourceSessionId = ?1 AND targetAgent = ?2 AND status = 'verified'
                ORDER BY verifiedAt DESC LIMIT 1
                "#,
            )?;
            let rows = stmt.query_map(params![source_session_id, target_agent.raw()], |row| {
                Ok(mapping_from_row(row))
            })?;
            for row in rows {
                if let Some(mapping) = row? {
                    return Ok(Some(mapping));
                }
            }
            Ok(None)
        })
    }

    pub fn save_validations(&self, validations: &[MigrationValidationResult]) -> CoreResult<()> {
        self.database.with_tx(|tx| {
            for result in validations {
                tx.execute(
                    r#"
                    INSERT OR REPLACE INTO validation_result (id, jobId, "check", severity, passed, detail)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    "#,
                    params![
                        result.id,
                        result.job_id,
                        result.check,
                        severity_raw(result.severity),
                        result.passed,
                        result.detail,
                    ],
                )?;
            }
            Ok(())
        })
    }

    pub fn validations(&self, job_id: &str) -> CoreResult<Vec<MigrationValidationResult>> {
        self.database.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT * FROM validation_result WHERE jobId = ?1 ORDER BY rowid",
            )?;
            let rows = stmt.query_map(params![job_id], |row| {
                let severity_text: String = row.get("severity")?;
                Ok(MigrationValidationResult {
                    id: row.get("id")?,
                    job_id: row.get("jobId")?,
                    check: row.get("check")?,
                    severity: severity_from_raw(&severity_text).unwrap_or(ValidationSeverity::Error),
                    passed: row.get("passed")?,
                    detail: row.get("detail")?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn save_backup(&self, backup: &BackupRecord) -> CoreResult<()> {
        let created_at = db_format(&backup.created_at);
        let restored_at = db_datetime(&backup.restored_at);
        self.database.with_conn(|conn| {
            conn.execute(
                r#"
                INSERT OR REPLACE INTO backup_record (
                    id, createdAt, originalPath, backupPath, sizeBytes, sha256, integrityResult,
                    sessionCount, messageCount, jobId, restoredAt
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                "#,
                params![
                    backup.id,
                    created_at,
                    backup.original_path,
                    backup.backup_path,
                    backup.size_bytes,
                    backup.sha256,
                    backup.integrity_result,
                    backup.session_count as i64,
                    backup.message_count as i64,
                    backup.job_id,
                    restored_at,
                ],
            )?;
            Ok(())
        })
    }

    pub fn backups(&self, limit: usize) -> CoreResult<Vec<BackupRecord>> {
        self.database.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT * FROM backup_record ORDER BY createdAt DESC LIMIT ?1")?;
            let rows = stmt.query_map(params![limit as i64], backup_from_row)?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })
    }

    pub fn backup(&self, id: &str) -> CoreResult<Option<BackupRecord>> {
        Ok(self.backups(1_000)?.into_iter().find(|backup| backup.id == id))
    }
}

fn status_raw(status: MigrationJobStatus) -> &'static str {
    match status {
        MigrationJobStatus::BackingUp => "backingUp",
        MigrationJobStatus::Migrating => "migrating",
        MigrationJobStatus::Verifying => "verifying",
        MigrationJobStatus::Succeeded => "succeeded",
        MigrationJobStatus::SucceededWithWarnings => "succeededWithWarnings",
        MigrationJobStatus::Failed => "failed",
        MigrationJobStatus::FailedVerification => "failedVerification",
        MigrationJobStatus::Restored => "restored",
    }
}

fn status_from_raw(raw: &str) -> Option<MigrationJobStatus> {
    match raw {
        "backingUp" => Some(MigrationJobStatus::BackingUp),
        "migrating" => Some(MigrationJobStatus::Migrating),
        "verifying" => Some(MigrationJobStatus::Verifying),
        "succeeded" => Some(MigrationJobStatus::Succeeded),
        "succeededWithWarnings" => Some(MigrationJobStatus::SucceededWithWarnings),
        "failed" => Some(MigrationJobStatus::Failed),
        "failedVerification" => Some(MigrationJobStatus::FailedVerification),
        "restored" => Some(MigrationJobStatus::Restored),
        _ => None,
    }
}

fn severity_raw(severity: ValidationSeverity) -> &'static str {
    match severity {
        ValidationSeverity::Error => "error",
        ValidationSeverity::Warning => "warning",
        ValidationSeverity::Info => "info",
    }
}

fn severity_from_raw(raw: &str) -> Option<ValidationSeverity> {
    match raw {
        "error" => Some(ValidationSeverity::Error),
        "warning" => Some(ValidationSeverity::Warning),
        "info" => Some(ValidationSeverity::Info),
        _ => None,
    }
}

fn mapping_status_raw(status: MappingStatus) -> &'static str {
    match status {
        MappingStatus::Verified => "verified",
        MappingStatus::Unverified => "unverified",
        MappingStatus::Failed => "failed",
    }
}

fn mapping_status_from_raw(raw: &str) -> Option<MappingStatus> {
    match raw {
        "verified" => Some(MappingStatus::Verified),
        "unverified" => Some(MappingStatus::Unverified),
        "failed" => Some(MappingStatus::Failed),
        _ => None,
    }
}

fn job_from_row(row: &Row<'_>) -> Option<MigrationJob> {
    let status_text: String = row.get("status").ok()?;
    let status = status_from_raw(&status_text)?;
    let selection_text: String = row.get("selectionJSON").ok()?;
    let selection = serde_json::from_str::<MigrationSelection>(&selection_text).unwrap_or_default();
    let created_text: String = row.get("createdAt").ok()?;
    let created_at = parse_datetime(&created_text).unwrap_or_else(Utc::now);
    let finished_text: Option<String> = row.get("finishedAt").ok()?;
    let finished_at = parse_db_datetime(finished_text);
    let session_count: i64 = row.get("sessionCount").ok()?;
    Some(MigrationJob {
        id: row.get("id").ok()?,
        created_at,
        finished_at,
        status,
        selection,
        plan_id: row.get("planId").ok()?,
        session_count: session_count.max(0) as usize,
        writer_version: row.get("writerVersion").ok()?,
        operation: row.get("operation").ok()?,
        stdout_excerpt: row.get("stdoutExcerpt").ok()?,
        stderr_excerpt: row.get("stderrExcerpt").ok()?,
        backup_id: row.get("backupId").ok()?,
        summary: row.get("summary").ok()?,
    })
}

fn mapping_from_row(row: &Row<'_>) -> Option<SessionMapping> {
    let source_text: String = row.get("sourceAgent").ok()?;
    let target_text: String = row.get("targetAgent").ok()?;
    let status_text: String = row.get("status").ok()?;
    let source_agent = AgentKind::from_raw(&source_text)?;
    let target_agent = AgentKind::from_raw(&target_text)?;
    let status = mapping_status_from_raw(&status_text)?;
    let verified_text: Option<String> = row.get("verifiedAt").ok()?;
    Some(SessionMapping {
        id: row.get("id").ok()?,
        job_id: row.get("jobId").ok()?,
        source_agent,
        source_session_id: row.get("sourceSessionId").ok()?,
        target_agent,
        target_session_id: row.get("targetSessionId").ok()?,
        status,
        verified_at: parse_db_datetime(verified_text),
    })
}

fn backup_from_row(row: &Row<'_>) -> rusqlite::Result<BackupRecord> {
    let created_text: String = row.get("createdAt")?;
    let restored_text: Option<String> = row.get("restoredAt")?;
    Ok(BackupRecord {
        id: row.get("id")?,
        created_at: parse_datetime(&created_text).unwrap_or_else(Utc::now),
        original_path: row.get("originalPath")?,
        backup_path: row.get("backupPath")?,
        size_bytes: row.get("sizeBytes")?,
        sha256: row.get("sha256")?,
        integrity_result: row.get("integrityResult")?,
        session_count: row.get::<_, i64>("sessionCount")?.max(0) as usize,
        message_count: row.get::<_, i64>("messageCount")?.max(0) as usize,
        job_id: row.get("jobId")?,
        restored_at: parse_db_datetime(restored_text),
    })
}
