use crate::agents::CoreResult;
use crate::db;
use crate::migration::{errors, BackupKind};
use crate::models::BackupRecord;
use crate::util::{self, sha256_string};
use chrono::{DateTime, Utc};
use rusqlite::{backup::Backup, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

/// Consistent database copies made with SQLite's online-backup API. A plain file copy of a WAL
/// database can miss committed pages that are still in the `-wal` file, so copies are never made
/// that way.
#[derive(Debug, Clone, Copy, Default)]
pub struct BackupManager;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    #[serde(with = "iso8601_date")]
    pub created_at: DateTime<Utc>,
    pub original_path: String,
    pub backup_file: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub integrity_result: String,
    pub session_count: usize,
    pub message_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupVerification {
    pub integrity: String,
    pub sessions: usize,
    pub messages: usize,
}

impl BackupManager {
    pub fn new() -> Self {
        Self
    }

    /// Writes a consistent copy of `source` to `destination` and returns its checksum and counts.
    pub fn copy_database(&self, source: &Path, destination: &Path) -> CoreResult<()> {
        if !source.exists() {
            return Err(errors::destination_missing(source.to_string_lossy()));
        }
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        if destination.exists() {
            fs::remove_file(destination)?;
        }
        remove_sidecars(destination);

        let source_conn = db::open_read_only(source)?;
        let mut destination_conn = Connection::open(destination)?;
        {
            let backup = Backup::new(&source_conn, &mut destination_conn)?;
            backup.run_to_completion(100, Duration::from_millis(0), None)?;
        }
        // Make the copy self-contained: a single file with no -wal or -shm sidecar.
        destination_conn.query_row("PRAGMA journal_mode = DELETE", [], |row| row.get::<_, String>(0))?;
        drop(destination_conn);
        drop(source_conn);
        remove_sidecars(destination);
        Ok(())
    }

    /// Creates a verified backup in its own timestamped directory and writes `manifest.json`.
    pub fn create_backup_of(
        &self,
        source: &Path,
        backup_root: &Path,
        job_id: Option<&str>,
        label: &str,
        now: DateTime<Utc>,
    ) -> CoreResult<BackupRecord> {
        let directory = backup_directory(backup_root, job_id, now);
        let file_name = source
            .file_name()
            .map(|name| name.to_os_string())
            .unwrap_or_else(|| "database".into());
        let file = directory.join(file_name);

        if let Err(error) = self.copy_database(source, &file) {
            let _ = fs::remove_dir_all(&directory);
            return Err(errors::backup_failed(error.to_string()));
        }

        let verification = match self.verify(&file) {
            Ok(verification) => verification,
            Err(error) => {
                let _ = fs::remove_dir_all(&directory);
                return Err(errors::backup_failed(error.to_string()));
            }
        };
        if verification.integrity != "ok" {
            let _ = fs::remove_dir_all(&directory);
            return Err(errors::backup_failed(format!(
                "Backup integrity check returned {}.",
                verification.integrity
            )));
        }

        let digest = util::sha256_file(&file)?;
        let size = fs::metadata(&file).map(|meta| meta.len() as i64).unwrap_or(0);
        let manifest = BackupManifest {
            created_at: now,
            original_path: source.to_string_lossy().to_string(),
            backup_file: file
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
            size_bytes: size,
            sha256: digest.clone(),
            integrity_result: verification.integrity.clone(),
            session_count: verification.sessions,
            message_count: verification.messages,
            job_id: job_id.map(str::to_string),
            label: label.to_string(),
        };
        write_manifest(&directory, &manifest)?;

        Ok(BackupRecord {
            id: Uuid::new_v4().to_string(),
            created_at: now,
            original_path: source.to_string_lossy().to_string(),
            backup_path: file.to_string_lossy().to_string(),
            size_bytes: size,
            sha256: digest,
            integrity_result: verification.integrity,
            session_count: verification.sessions,
            message_count: verification.messages,
            job_id: job_id.map(str::to_string),
            restored_at: None,
        })
    }

    /// Backs up a destination according to its storage kind.
    pub fn create_backup(
        &self,
        kind: &BackupKind,
        backup_root: &Path,
        job_id: Option<&str>,
        label: &str,
        now: DateTime<Utc>,
    ) -> CoreResult<BackupRecord> {
        match kind {
            BackupKind::Sqlite(path) => {
                self.create_backup_of(path, backup_root, job_id, label, now)
            }
            BackupKind::Files { root, index_files } => {
                self.create_file_backup(root, index_files, backup_root, job_id, label, now)
            }
        }
    }

    /// Copies index files and records the destination listing so restore can delete files this job created.
    pub fn create_file_backup(
        &self,
        root: &Path,
        index_files: &[PathBuf],
        backup_root: &Path,
        job_id: Option<&str>,
        label: &str,
        now: DateTime<Utc>,
    ) -> CoreResult<BackupRecord> {
        let directory = backup_directory(backup_root, job_id, now);
        fs::create_dir_all(&directory)?;

        let result: CoreResult<(Vec<String>, Vec<String>)> = (|| -> CoreResult<(Vec<String>, Vec<String>)> {
            let mut copied: Vec<String> = Vec::new();
            for file in index_files {
                if !file.exists() {
                    continue;
                }
                let name = file
                    .file_name()
                    .map(|value| value.to_os_string())
                    .unwrap_or_else(|| "index".into());
                let target = directory.join(name);
                if is_database_file(file) {
                    self.copy_database(file, &target)?;
                } else {
                    fs::copy(file, &target)?;
                }
                copied.push(file.to_string_lossy().to_string());
            }

            let listing = relative_listing(root);
            let listing_data = serde_json::to_vec(&listing)?;
            fs::write(directory.join("listing.json"), &listing_data)?;
            Ok((listing, copied))
        })();

        let (listing, copied) = match result {
            Ok(value) => value,
            Err(error) => {
                let _ = fs::remove_dir_all(&directory);
                return Err(error);
            }
        };

        let material = format!("{}{}", listing.join("\n"), copied.join("\n"));
        let digest = sha256_string(&material);
        let listing_data = serde_json::to_vec(&listing)?;
        let manifest = BackupManifest {
            created_at: now,
            original_path: root.to_string_lossy().to_string(),
            backup_file: "listing.json".to_string(),
            size_bytes: listing_data.len() as i64,
            sha256: digest.clone(),
            integrity_result: "ok".to_string(),
            session_count: listing.len(),
            message_count: 0,
            job_id: job_id.map(str::to_string),
            label: label.to_string(),
        };
        if let Err(error) = write_manifest(&directory, &manifest) {
            let _ = fs::remove_dir_all(&directory);
            return Err(error);
        }

        Ok(BackupRecord {
            id: Uuid::new_v4().to_string(),
            created_at: now,
            original_path: root.to_string_lossy().to_string(),
            backup_path: directory.to_string_lossy().to_string(),
            size_bytes: listing_data.len() as i64,
            sha256: digest,
            integrity_result: "ok".to_string(),
            session_count: listing.len(),
            message_count: 0,
            job_id: job_id.map(str::to_string),
            restored_at: None,
        })
    }

    pub fn record_created_paths(&self, paths: &[String], backup: &BackupRecord) -> CoreResult<()> {
        let backup_path = Path::new(&backup.backup_path);
        let is_directory = backup_path.is_dir() || backup.backup_path.ends_with('/');
        let directory = if is_directory {
            backup_path.to_path_buf()
        } else {
            backup_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| backup_path.to_path_buf())
        };
        let data = serde_json::to_vec(paths)?;
        fs::write(directory.join("created.json"), data)?;
        Ok(())
    }

    /// Restores a file-destination backup: put index files back and delete paths this job created.
    pub fn restore_files(
        &self,
        backup_directory: &Path,
        destination_root: &Path,
        index_files: &[PathBuf],
    ) -> CoreResult<()> {
        let listing_path = backup_directory.join("listing.json");
        if !listing_path.exists() {
            return Err(errors::backup_not_found());
        }
        let before: BTreeSet<String> = fs::read(&listing_path)
            .ok()
            .and_then(|data| serde_json::from_slice::<Vec<String>>(&data).ok())
            .map(|items| items.into_iter().collect())
            .unwrap_or_default();
        let created: Vec<String> = fs::read(backup_directory.join("created.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Vec<String>>(&data).ok())
            .unwrap_or_default();
        for path in created {
            remove_path_any(Path::new(&path));
        }
        let after: BTreeSet<String> = relative_listing(destination_root).into_iter().collect();
        for extra in after.difference(&before) {
            remove_path_any(&destination_root.join(extra));
        }
        for file in index_files {
            let Some(name) = file.file_name() else {
                continue;
            };
            let backup = backup_directory.join(name);
            if !backup.exists() {
                continue;
            }
            if file.exists() {
                remove_path_any(file);
            }
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent)?;
            }
            if is_database_file(file) {
                self.copy_database(&backup, file)?;
            } else {
                fs::copy(&backup, file)?;
            }
        }
        Ok(())
    }

    /// Restores `backup_file` over `destination`. The caller must confirm that the destination application
    /// is closed. A pre-restore backup should be taken by the caller first.
    pub fn restore(&self, backup_file: &Path, over: &Path) -> CoreResult<()> {
        if !backup_file.exists() {
            return Err(errors::backup_not_found());
        }
        let verification = self.verify(backup_file)?;
        if verification.integrity != "ok" {
            return Err(errors::restore_refused(format!(
                "The backup failed its integrity check ({}).",
                verification.integrity
            )));
        }
        let source_conn = db::open_read_only(backup_file)?;
        if let Some(parent) = over.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut destination_conn = Connection::open(over)?;
        {
            let backup = Backup::new(&source_conn, &mut destination_conn)?;
            backup.run_to_completion(100, Duration::from_millis(0), None)?;
        }
        drop(destination_conn);
        drop(source_conn);
        Ok(())
    }

    /// Keeps the newest `keep` backup directories and removes the rest.
    pub fn prune(&self, backup_root: &Path, keep: usize) -> CoreResult<()> {
        if keep == 0 {
            return Ok(());
        }
        let mut directories: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(backup_root) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if path.join("manifest.json").exists() {
                    directories.push(path);
                }
            }
        }
        directories.sort_by(|left, right| {
            let left_name = left.file_name().unwrap_or_default().to_os_string();
            let right_name = right.file_name().unwrap_or_default().to_os_string();
            right_name.cmp(&left_name)
        });
        for stale in directories.into_iter().skip(keep) {
            fs::remove_dir_all(&stale)?;
        }
        Ok(())
    }

    pub fn verify(&self, database_at: &Path) -> CoreResult<BackupVerification> {
        let _ = fs::metadata(database_at)?;
        let conn = db::open_read_only(database_at)?;
        let integrity: Option<String> = conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
            .optional()?;
        let integrity = integrity.unwrap_or_else(|| "unknown".to_string());
        let sessions = table_count(&conn, "session_v2")? + table_count(&conn, "session")?;
        let messages = table_count(&conn, "session_message")? + table_count(&conn, "message")?;
        Ok(BackupVerification {
            integrity,
            sessions,
            messages,
        })
    }

    pub fn relative_listing(root: &Path) -> Vec<String> {
        relative_listing(root)
    }
}

fn table_count(conn: &Connection, table: &str) -> CoreResult<usize> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |row| row.get(0),
    )?;
    if exists == 0 {
        return Ok(0);
    }
    let quoted = table.replace('"', "\"\"");
    let count: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM \"{quoted}\""), [], |row| row.get(0))?;
    Ok(count.max(0) as usize)
}

fn backup_directory(backup_root: &Path, job_id: Option<&str>, now: DateTime<Utc>) -> PathBuf {
    let stamp = now.format("%Y%m%d-%H%M%S").to_string();
    let suffix = match job_id {
        Some(id) => id.chars().take(8).collect::<String>(),
        None => Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(8)
            .collect::<String>(),
    };
    backup_root.join(format!("{stamp}-{suffix}"))
}

fn is_database_file(path: &Path) -> bool {
    let extension_sqlite = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension == "sqlite")
        .unwrap_or(false);
    let name_db = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.ends_with(".db"))
        .unwrap_or(false);
    extension_sqlite || name_db
}

fn relative_listing(root: &Path) -> Vec<String> {
    if !root.exists() {
        return Vec::new();
    }
    let mut paths: Vec<String> = Vec::new();
    for entry in walkdir::WalkDir::new(root).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        if let Ok(relative) = entry.path().strip_prefix(root) {
            paths.push(relative.to_string_lossy().to_string());
        }
    }
    paths.sort();
    paths
}

fn write_manifest(directory: &Path, manifest: &BackupManifest) -> CoreResult<()> {
    let value = serde_json::to_value(manifest)?;
    let text = serde_json::to_string_pretty(&value)?;
    fs::write(directory.join("manifest.json"), text)?;
    Ok(())
}

fn sidecar_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = sidecar_path(path, suffix);
        if sidecar.exists() {
            let _ = fs::remove_file(sidecar);
        }
    }
}

fn remove_path_any(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = fs::remove_file(path);
    }
}

mod iso8601_date {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(date: &DateTime<Utc>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&date.to_rfc3339_opts(SecondsFormat::Secs, true))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<DateTime<Utc>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        crate::util::parse_datetime(&text)
            .ok_or_else(|| serde::de::Error::custom("invalid ISO8601 date"))
    }
}


