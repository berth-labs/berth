use chrono::{TimeZone, Utc};
use rusqlite::Connection;
use berth_core::db::AppDatabase;
use berth_core::migration::{BackupKind, BackupManager, MigrationRepository};
use berth_core::models::*;
use berth_core::util;
use std::path::{Path, PathBuf};

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[test]
fn migration_backup_includes_committed_rows_still_in_the_wal_file() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("live.db");
    let conn = Connection::open(&live).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT);
        INSERT INTO notes (body) VALUES ('kept in wal');
        CREATE TABLE session (id TEXT PRIMARY KEY, title TEXT);
        INSERT INTO session (id, title) VALUES ('ses-1', 'one');
        CREATE TABLE message (id TEXT PRIMARY KEY, data TEXT);
        INSERT INTO message (id, data) VALUES ('m-1', 'a'), ('m-2', 'b');
        "#,
    )
    .unwrap();
    assert!(sidecar(&live, "-wal").exists(), "row is still in the WAL");

    let backup_root = dir.path().join("backups");
    let now = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
    let record = BackupManager::new()
        .create_backup(
            &BackupKind::Sqlite(live.clone()),
            &backup_root,
            Some("job-12345678"),
            "test",
            now,
        )
        .unwrap();

    assert_eq!(record.integrity_result, "ok");
    assert_eq!(record.session_count, 1);
    assert_eq!(record.message_count, 2);
    assert!(record.size_bytes > 0);
    assert_eq!(record.sha256.len(), 64);
    assert_eq!(
        record.sha256,
        util::sha256_file(Path::new(&record.backup_path)).unwrap()
    );
    let backup_file = Path::new(&record.backup_path);
    assert!(backup_file.exists());
    assert!(!sidecar(backup_file, "-wal").exists(), "no WAL sidecar");
    assert!(!sidecar(backup_file, "-shm").exists(), "no SHM sidecar");
    let directory = backup_file.parent().unwrap();
    assert_eq!(
        directory.file_name().and_then(|name| name.to_str()),
        Some("20260102-030405-job-1234")
    );
    assert!(directory.join("manifest.json").exists());

    let backup = Connection::open(backup_file).unwrap();
    let body: String = backup
        .query_row("SELECT body FROM notes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(body, "kept in wal");
    let integrity: String = backup
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    drop(backup);
    drop(conn);

    let live_conn = Connection::open(&live).unwrap();
    live_conn
        .execute("UPDATE notes SET body = 'changed'", [])
        .unwrap();
    drop(live_conn);
    BackupManager::new()
        .restore(backup_file, &live)
        .unwrap();
    let restored = Connection::open(&live).unwrap();
    let body: String = restored
        .query_row("SELECT body FROM notes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(body, "kept in wal");
    let integrity: String = restored
        .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
}

#[test]
fn migration_backup_restore_refuses_missing_or_corrupt_files() {
    let dir = tempfile::tempdir().unwrap();
    let manager = BackupManager::new();
    let missing = dir.path().join("missing.db");
    let destination = dir.path().join("destination.db");
    let error = manager.restore(&missing, &destination).unwrap_err();
    assert!(error.to_string().contains("missing"), "{error}");

    let corrupt = dir.path().join("corrupt.db");
    std::fs::write(&corrupt, b"this is not a sqlite database").unwrap();
    let result = manager.restore(&corrupt, &destination);
    assert!(result.is_err(), "corrupt backup must be refused");
}

#[test]
fn migration_backup_prune_keeps_newest_directories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("backups");
    for name in [
        "20260101-000000-a",
        "20260102-000000-b",
        "20260103-000000-c",
    ] {
        let directory = root.join(name);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("manifest.json"), "{}").unwrap();
    }
    let manager = BackupManager::new();
    manager.prune(&root, 2).unwrap();
    let mut remaining: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    remaining.sort();
    assert_eq!(
        remaining,
        vec![
            "20260102-000000-b".to_string(),
            "20260103-000000-c".to_string()
        ]
    );

    // keep == 0 is a no-op, matching the reference implementation.
    manager.prune(&root, 0).unwrap();
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
}

#[test]
fn migration_file_backup_and_restore_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("destination");
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    std::fs::write(root.join("sessions/a.jsonl"), "session-a").unwrap();
    std::fs::write(root.join("sessions/b.txt"), "session-b").unwrap();
    let index_json = root.join("index.jsonl");
    let index_sqlite = root.join("index.sqlite");
    std::fs::write(&index_json, "index-one").unwrap();
    {
        let conn = Connection::open(&index_sqlite).unwrap();
        conn.execute_batch(
            "CREATE TABLE notes (body TEXT); INSERT INTO notes VALUES ('original');",
        )
        .unwrap();
    }
    let backup_root = dir.path().join("backups");
    let now = Utc.with_ymd_and_hms(2026, 3, 4, 5, 6, 7).unwrap();
    let manager = BackupManager::new();
    let index_files = vec![index_json.clone(), index_sqlite.clone()];
    let record = manager
        .create_backup(
            &BackupKind::Files {
                root: root.clone(),
                index_files: index_files.clone(),
            },
            &backup_root,
            Some("job-abcdefgh"),
            "pre-migration",
            now,
        )
        .unwrap();

    assert_eq!(record.integrity_result, "ok");
    assert_eq!(record.sha256.len(), 64);
    let backup_dir = PathBuf::from(&record.backup_path);
    assert!(backup_dir.is_dir());
    assert!(backup_dir.join("listing.json").exists());
    assert!(backup_dir.join("manifest.json").exists());
    assert!(backup_dir.join("index.jsonl").exists());
    assert!(backup_dir.join("index.sqlite").exists());
    let listing: Vec<String> =
        serde_json::from_slice(&std::fs::read(backup_dir.join("listing.json")).unwrap()).unwrap();
    assert_eq!(
        listing,
        vec![
            "index.jsonl".to_string(),
            "index.sqlite".to_string(),
            "sessions/a.jsonl".to_string(),
            "sessions/b.txt".to_string()
        ]
    );
    assert_eq!(record.session_count, 4);
    let material = format!(
        "{}{}",
        listing.join("\n"),
        vec![
            index_json.to_string_lossy().to_string(),
            index_sqlite.to_string_lossy().to_string()
        ]
        .join("\n")
    );
    assert_eq!(record.sha256, util::sha256_string(&material));

    // Mutate the destination after the backup and create new paths.
    std::fs::write(&index_json, "index-changed").unwrap();
    {
        let conn = Connection::open(&index_sqlite).unwrap();
        conn.execute("UPDATE notes SET body = 'changed'", []).unwrap();
    }
    let extra = root.join("created-after-backup.txt");
    std::fs::write(&extra, "extra").unwrap();
    let created_by_job = root.join("created-by-job.txt");
    std::fs::write(&created_by_job, "job output").unwrap();
    manager
        .record_created_paths(
            &[created_by_job.to_string_lossy().to_string()],
            &record,
        )
        .unwrap();
    assert!(backup_dir.join("created.json").exists());

    manager
        .restore_files(&backup_dir, &root, &index_files)
        .unwrap();
    assert_eq!(std::fs::read_to_string(&index_json).unwrap(), "index-one");
    let conn = Connection::open(&index_sqlite).unwrap();
    let body: String = conn
        .query_row("SELECT body FROM notes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(body, "original");
    assert!(!extra.exists(), "files created after the backup are removed");
    assert!(!created_by_job.exists(), "created paths are removed");
    assert!(root.join("sessions/a.jsonl").exists());
}

#[test]
fn migration_repository_round_trips_jobs_mappings_validations_and_backups() {
    let db = AppDatabase::open_in_memory().unwrap();
    let repo = MigrationRepository::new(db.clone());
    let now = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap()
        + chrono::Duration::milliseconds(789);
    let selection = MigrationSelection {
        source_agent: AgentKind::ClaudeCode,
        target_agent: AgentKind::OpenCode,
        selected_session_ids: vec!["claude-code:a".to_string()],
    };
    let job = MigrationJob {
        id: "job-1".to_string(),
        created_at: now,
        finished_at: None,
        status: MigrationJobStatus::BackingUp,
        selection: selection.clone(),
        plan_id: "plan-1".to_string(),
        session_count: 2,
        writer_version: Some("writer-1".to_string()),
        operation: String::new(),
        stdout_excerpt: String::new(),
        stderr_excerpt: String::new(),
        backup_id: None,
        summary: "starting".to_string(),
    };
    repo.save_job(&job).unwrap();

    let mapping = SessionMapping {
        id: "mapping-1".to_string(),
        job_id: "job-1".to_string(),
        source_agent: AgentKind::ClaudeCode,
        source_session_id: "claude-code:a".to_string(),
        target_agent: AgentKind::OpenCode,
        target_session_id: Some("ses_a".to_string()),
        status: MappingStatus::Verified,
        verified_at: Some(now),
    };
    repo.save_mappings(&[mapping.clone()]).unwrap();
    let validation = MigrationValidationResult {
        id: "validation-1".to_string(),
        job_id: "job-1".to_string(),
        check: "database.integrity".to_string(),
        severity: ValidationSeverity::Error,
        passed: true,
        detail: "Integrity check returned ok.".to_string(),
    };
    repo.save_validations(&[validation.clone()]).unwrap();

    // Upserting the job must not cascade-delete its history.
    let mut updated = job.clone();
    updated.status = MigrationJobStatus::Failed;
    updated.finished_at = Some(now);
    updated.operation = "changed operation".to_string();
    updated.stderr_excerpt = "error excerpt".to_string();
    updated.backup_id = Some("backup-1".to_string());
    updated.summary = "failed".to_string();
    repo.save_job(&updated).unwrap();
    assert_eq!(repo.job_count().unwrap(), 1);
    let jobs = repo.jobs(50).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].id, "job-1");
    assert_eq!(jobs[0].status, MigrationJobStatus::Failed);
    assert_eq!(jobs[0].created_at, now);
    assert_eq!(jobs[0].finished_at, Some(now));
    assert_eq!(jobs[0].selection, selection);
    assert_eq!(jobs[0].summary, "failed");
    assert_eq!(jobs[0].backup_id.as_deref(), Some("backup-1"));

    let mappings = repo.mappings("job-1").unwrap();
    assert_eq!(mappings, vec![mapping]);
    let validations = repo.validations("job-1").unwrap();
    assert_eq!(validations, vec![validation]);
    assert_eq!(
        repo.latest_verified_mapping("claude-code:a", AgentKind::OpenCode)
            .unwrap()
            .map(|mapping| mapping.target_session_id),
        Some(Some("ses_a".to_string()))
    );

    // A newer verified mapping wins; unverified/failed ones are ignored.
    let later = now + chrono::Duration::seconds(10);
    let mut job2 = job.clone();
    job2.id = "job-2".to_string();
    job2.created_at = later;
    repo.save_job(&job2).unwrap();
    let newer = SessionMapping {
        id: "mapping-2".to_string(),
        job_id: "job-2".to_string(),
        source_agent: AgentKind::ClaudeCode,
        source_session_id: "claude-code:a".to_string(),
        target_agent: AgentKind::OpenCode,
        target_session_id: Some("ses_newer".to_string()),
        status: MappingStatus::Verified,
        verified_at: Some(later),
    };
    let failed = SessionMapping {
        id: "mapping-3".to_string(),
        job_id: "job-2".to_string(),
        source_agent: AgentKind::ClaudeCode,
        source_session_id: "claude-code:a".to_string(),
        target_agent: AgentKind::OpenCode,
        target_session_id: Some("ses_failed".to_string()),
        status: MappingStatus::Unverified,
        verified_at: Some(later + chrono::Duration::seconds(5)),
    };
    repo.save_mappings(&[newer.clone(), failed]).unwrap();
    assert_eq!(
        repo.latest_verified_mapping("claude-code:a", AgentKind::OpenCode)
            .unwrap()
            .map(|mapping| mapping.target_session_id),
        Some(Some("ses_newer".to_string()))
    );
    let job2_mappings = repo.mappings("job-2").unwrap();
    assert_eq!(job2_mappings.len(), 2);
    assert_eq!(
        job2_mappings
            .iter()
            .map(|mapping| mapping.id.as_str())
            .collect::<Vec<_>>(),
        vec!["mapping-2", "mapping-3"]
    );
    assert_eq!(repo.jobs(1).unwrap()[0].id, "job-2");

    let backup_old = BackupRecord {
        id: "backup-1".to_string(),
        created_at: now,
        original_path: "/tmp/opencode.db".to_string(),
        backup_path: "/tmp/backups/a/opencode.db".to_string(),
        size_bytes: 100,
        sha256: "a".repeat(64),
        integrity_result: "ok".to_string(),
        session_count: 1,
        message_count: 2,
        job_id: Some("job-1".to_string()),
        restored_at: None,
    };
    let backup_new = BackupRecord {
        id: "backup-2".to_string(),
        created_at: later,
        original_path: "/tmp/opencode.db".to_string(),
        backup_path: "/tmp/backups/b/opencode.db".to_string(),
        size_bytes: 250,
        sha256: "b".repeat(64),
        integrity_result: "ok".to_string(),
        session_count: 3,
        message_count: 4,
        job_id: None,
        restored_at: None,
    };
    repo.save_backup(&backup_old).unwrap();
    repo.save_backup(&backup_new).unwrap();
    assert_eq!(repo.backup_totals().unwrap(), (2, 350));
    let backups = repo.backups(10).unwrap();
    assert_eq!(backups.len(), 2);
    assert_eq!(backups[0].id, "backup-2");
    assert_eq!(backups[1].id, "backup-1");
    assert_eq!(repo.backups(1).unwrap().len(), 1);
    assert_eq!(repo.backup("backup-1").unwrap(), Some(backup_old.clone()));
    assert!(repo.backup("missing").unwrap().is_none());

    let mut restored = backup_old.clone();
    restored.restored_at = Some(later);
    repo.save_backup(&restored).unwrap();
    assert_eq!(
        repo.backup("backup-1").unwrap().unwrap().restored_at,
        Some(later)
    );
    assert!(db.in_memory_flag());
}
