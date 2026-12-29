use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;
use berth_core::agents::{CoreError, CoreResult};
use berth_core::db::AppDatabase;
use berth_core::environment::{AppPaths, HostEnvironment};
use berth_core::migration::{
    BackupKind, ConversationNormalizer, DestinationAccess, DestinationCounts, DestinationWriter,
    MigrationCatalog, MigrationEngine, MigrationValidator, OriginRecord, PreparedWrite,
    ValidationExpectations, WriteReceipt, WriterInput,
};
use berth_core::models::*;
use berth_core::util;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MAIN_ORIGIN: &str = "11111111-1111-4111-8111-111111111111";
const SUB_ORIGIN: &str = "aaaa1111bbbb2222";

fn fake_target_id(origin_id: &str) -> String {
    format!("fake-{origin_id}")
}

fn init_fake_destination(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS fake_sessions (
            id TEXT PRIMARY KEY NOT NULL,
            origin_id TEXT NOT NULL,
            origin_agent TEXT,
            title TEXT NOT NULL,
            parent_target_id TEXT,
            messages INTEGER NOT NULL,
            user_prompts INTEGER NOT NULL,
            tool_calls INTEGER NOT NULL
        );
        "#,
    )
    .unwrap();
}

#[derive(Default)]
struct FakeFlags {
    fail_apply: bool,
    skip_write: bool,
}

#[derive(Clone)]
struct FakeAccess {
    ready: Arc<AtomicBool>,
}

impl DestinationAccess for FakeAccess {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        if !self.ready.load(Ordering::SeqCst) {
            return Ok(WriterStatus {
                is_ready: false,
                detail: "Fake destination is not ready.".to_string(),
                writer_version: "fake-1".to_string(),
            });
        }
        if !destination.exists() {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!(
                    "The fake destination store was not found at {}.",
                    destination.to_string_lossy()
                ),
                writer_version: "fake-1".to_string(),
            });
        }
        Ok(WriterStatus {
            is_ready: true,
            detail: "Ready.".to_string(),
            writer_version: "fake-1".to_string(),
        })
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        let conn = Connection::open(destination)?;
        let mut stmt = conn.prepare(
            "SELECT id, origin_id, origin_agent, title, parent_target_id FROM fake_sessions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |row| {
            let agent_raw: Option<String> = row.get(2)?;
            Ok(OriginRecord {
                target_session_id: row.get(0)?,
                origin_agent: agent_raw.and_then(|raw| AgentKind::from_raw(&raw)),
                origin_id: row.get(1)?,
                origin_parent_id: None,
                parent_target_session_id: row.get(4)?,
                title: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        let conn = Connection::open(destination)?;
        let mut stmt = conn.prepare(
            r#"
            SELECT id, origin_id, COALESCE(origin_agent, ''), title, COALESCE(parent_target_id, ''),
                   messages, user_prompts, tool_calls
            FROM fake_sessions ORDER BY id
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(format!(
                "{}|{}|{}|{}|{}|{}|{}|{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?
            ))
        })?;
        let mut lines = Vec::new();
        for row in rows {
            lines.push(row?);
        }
        Ok(util::sha256_string(&lines.join("\n")))
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let conn = Connection::open(destination)?;
        let mut stmt = conn.prepare("SELECT id FROM fake_sessions ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = BTreeSet::new();
        for row in rows {
            out.insert(row?);
        }
        Ok(out)
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts> {
        let conn = Connection::open(destination)?;
        let row: Option<(i64, i64, i64)> = conn
            .query_row(
                "SELECT messages, user_prompts, tool_calls FROM fake_sessions WHERE id = ?1",
                params![session_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        Ok(match row {
            Some((messages, user_prompts, tool_calls)) => DestinationCounts {
                messages: messages.max(0) as usize,
                user_prompts: user_prompts.max(0) as usize,
                tool_calls: tool_calls.max(0) as usize,
            },
            None => DestinationCounts::default(),
        })
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        let conn = Connection::open(destination)?;
        let value: String = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        Ok(value)
    }

    fn existing_project_ids(&self, _destination: &Path) -> CoreResult<BTreeSet<String>> {
        Ok(BTreeSet::new())
    }

    fn backup_kind(&self, destination: &Path) -> BackupKind {
        BackupKind::Sqlite(destination.to_path_buf())
    }

    fn target_session_id(&self, _source: AgentKind, origin_id: &str) -> String {
        fake_target_id(origin_id)
    }
}

#[derive(Debug, Clone)]
struct FakeRow {
    id: String,
    origin_id: String,
    origin_agent: String,
    title: String,
    parent_target_id: Option<String>,
    messages: usize,
    user_prompts: usize,
    tool_calls: usize,
}

#[derive(Debug)]
struct FakePayload {
    rows: Vec<FakeRow>,
}

#[derive(Clone)]
struct FakeWriter {
    flags: Arc<Mutex<FakeFlags>>,
}

fn insert_fake_row(conn: &Connection, row: &FakeRow) -> CoreResult<()> {
    conn.execute(
        r#"
        INSERT OR REPLACE INTO fake_sessions
            (id, origin_id, origin_agent, title, parent_target_id, messages, user_prompts, tool_calls)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        "#,
        params![
            row.id,
            row.origin_id,
            row.origin_agent,
            row.title,
            row.parent_target_id,
            row.messages as i64,
            row.user_prompts as i64,
            row.tool_calls as i64,
        ],
    )?;
    Ok(())
}

impl DestinationWriter for FakeWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn writer_version(&self) -> String {
        "fake-1".to_string()
    }

    fn prepare(
        &self,
        inputs: &[WriterInput],
        _destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let mut rows: Vec<FakeRow> = Vec::new();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        let mut projects: BTreeSet<String> = BTreeSet::new();
        let mut counts = LegacyCounts::default();
        for input in inputs {
            let normalized = ConversationNormalizer::normalize(&input.messages);
            for (reason, count) in normalized.skipped {
                *skipped.entry(reason).or_insert(0) += count;
            }
            if !existing_project_ids.contains(&input.session.project_id) {
                projects.insert(input.session.project_id.clone());
            }
            rows.push(FakeRow {
                id: fake_target_id(&input.session.original_id),
                origin_id: input.session.original_id.clone(),
                origin_agent: input.session.agent.raw().to_string(),
                title: input.session.title.clone(),
                parent_target_id: input.parent_target_id.clone(),
                messages: normalized.turns.len(),
                user_prompts: normalized.user_prompt_count,
                tool_calls: normalized.tool_call_count,
            });
            counts.sessions += 1;
            counts.messages += normalized.turns.len();
            counts.user_messages += normalized.user_prompt_count;
            counts.parts += normalized.turns.len();
            counts.tool_calls += normalized.tool_call_count;
        }
        counts.projects = projects.len();
        let target_id_by_origin = rows
            .iter()
            .map(|row| (row.origin_id.clone(), row.id.clone()))
            .collect();
        Ok(PreparedWrite {
            counts,
            skipped,
            target_id_by_origin,
            payload: Box::new(FakePayload { rows }),
        })
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let Some(payload) = prepared.payload.downcast_ref::<FakePayload>() else {
            return Err(CoreError::msg("invalid fake payload"));
        };
        let mut conn = Connection::open(destination)?;
        let tx = conn.transaction()?;
        let (fail_apply, skip_write) = {
            let flags = self.flags.lock().map_err(|_| CoreError::msg("flag lock poisoned"))?;
            (flags.fail_apply, flags.skip_write)
        };
        if fail_apply {
            if let Some(row) = payload.rows.first() {
                insert_fake_row(&tx, row)?;
            }
            return Err(CoreError::msg("simulated write failure"));
        }
        if skip_write {
            tx.commit()?;
            return Ok(WriteReceipt::default());
        }
        for row in &payload.rows {
            insert_fake_row(&tx, row)?;
        }
        tx.commit()?;
        Ok(WriteReceipt::default())
    }
}

struct StandardIds {
    main_id: String,
    sub_id: String,
    main_origin: String,
    sub_origin: String,
    main_file: PathBuf,
    sub_file: PathBuf,
}

struct Fixture {
    _root: tempfile::TempDir,
    home: PathBuf,
    source_root: PathBuf,
    db: AppDatabase,
    engine: MigrationEngine,
    destination: PathBuf,
    backup_root: PathBuf,
    access: FakeAccess,
    flags: Arc<Mutex<FakeFlags>>,
    running: Arc<Mutex<Vec<String>>>,
    messages: Arc<Mutex<HashMap<String, Vec<Message>>>>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let source_root = home.join(".claude");
        fs::create_dir_all(home.join(".claude/projects")).unwrap();
        fs::create_dir_all(home.join("sources")).unwrap();
        let backup_root = root.path().join("backups");
        fs::create_dir_all(&backup_root).unwrap();
        let destination = root.path().join("destination").join("opencode.db");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        init_fake_destination(&destination);

        let environment = HostEnvironment::isolated(&home);
        let paths = AppPaths::new(root.path().join("app"));
        let db = AppDatabase::open_in_memory().unwrap();
        let ready = Arc::new(AtomicBool::new(true));
        let access = FakeAccess {
            ready: ready.clone(),
        };
        let flags = Arc::new(Mutex::new(FakeFlags::default()));
        let writer = FakeWriter {
            flags: flags.clone(),
        };
        let mut catalog = MigrationCatalog::standard(&environment);
        catalog.writers.insert(AgentKind::OpenCode, Arc::new(writer));
        catalog
            .destinations
            .insert(AgentKind::OpenCode, Arc::new(access.clone()));

        let running: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let messages: Arc<Mutex<HashMap<String, Vec<Message>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let running_for_engine = running.clone();
        let messages_for_engine = messages.clone();
        let engine = MigrationEngine::new(environment, paths, db.clone(), catalog)
            .with_visibility(|| None)
            .with_running_processes(move |_| {
                running_for_engine
                    .lock()
                    .map(|guard| guard.clone())
                    .unwrap_or_default()
            })
            .with_message_loader(
                move |session: &SessionSummary, _source: AgentKind| -> CoreResult<Vec<Message>> {
                    Ok(messages_for_engine
                        .lock()
                        .map(|guard| guard.get(&session.id).cloned().unwrap_or_default())
                        .unwrap_or_default())
                },
            );

        Self {
            _root: root,
            home,
            source_root,
            db,
            engine,
            destination,
            backup_root,
            access,
            flags,
            running,
            messages,
        }
    }

    fn index_sessions(
        &self,
        sessions: &[SessionSummary],
        messages: &[(&str, Vec<Message>)],
    ) {
        self.db
            .replace_index(AgentKind::ClaudeCode, sessions, &[], Utc::now())
            .unwrap();
        let mut guard = self.messages.lock().unwrap();
        guard.clear();
        for (id, list) in messages {
            guard.insert((*id).to_string(), list.clone());
        }
    }

    fn standard_sessions(&self) -> StandardIds {
        let main_file = self.home.join("sources/main.jsonl");
        let sub_file = self.home.join("sources/sub.jsonl");
        fs::write(&main_file, b"{\"main\":true}\n").unwrap();
        fs::write(&sub_file, b"{\"sub\":true}\n").unwrap();

        let mut main = SessionSummary::new(
            AgentKind::ClaudeCode,
            MAIN_ORIGIN.to_string(),
            "project:test".to_string(),
            "/Users/test/app".to_string(),
            "Importer work".to_string(),
        );
        main.message_count = 4;
        main.tool_call_count = 1;
        main.source_path = Some(main_file.to_string_lossy().to_string());
        main.metadata
            .insert("userPromptCount".to_string(), json!(1));

        let mut sub = SessionSummary::new(
            AgentKind::ClaudeCode,
            SUB_ORIGIN.to_string(),
            "project:test".to_string(),
            "/Users/test/app".to_string(),
            "Research the API".to_string(),
        );
        sub.parent_session_id = Some(main.id.clone());
        sub.is_subagent = true;
        sub.message_count = 2;
        sub.source_path = Some(sub_file.to_string_lossy().to_string());
        sub.metadata
            .insert("userPromptCount".to_string(), json!(1));

        let main_messages = vec![
            Message {
                id: format!("{}:0", main.id),
                session_id: main.id.clone(),
                ordinal: 0,
                role: MessageRole::User,
                timestamp: None,
                model: None,
                content_parts: vec![ContentPart::Text {
                    text: "Build the importer".to_string(),
                }],
                metadata: BTreeMap::new(),
            },
            Message {
                id: format!("{}:1", main.id),
                session_id: main.id.clone(),
                ordinal: 1,
                role: MessageRole::Assistant,
                timestamp: None,
                model: Some("claude-opus-test".to_string()),
                content_parts: vec![
                    ContentPart::Reasoning {
                        text: "Plan the work".to_string(),
                    },
                    ContentPart::Text {
                        text: "Listing files.".to_string(),
                    },
                    ContentPart::ToolCall {
                        call: ToolCall {
                            id: Some("toolu_1".to_string()),
                            name: "Bash".to_string(),
                            input: json!({"command": "ls"}),
                            status: None,
                        },
                    },
                ],
                metadata: BTreeMap::new(),
            },
            Message {
                id: format!("{}:2", main.id),
                session_id: main.id.clone(),
                ordinal: 2,
                role: MessageRole::User,
                timestamp: None,
                model: None,
                content_parts: vec![ContentPart::ToolResult {
                    result: ToolResult {
                        call_id: Some("toolu_1".to_string()),
                        output: "file.txt".to_string(),
                        is_error: false,
                        raw: None,
                    },
                }],
                metadata: BTreeMap::new(),
            },
            Message {
                id: format!("{}:3", main.id),
                session_id: main.id.clone(),
                ordinal: 3,
                role: MessageRole::Assistant,
                timestamp: None,
                model: None,
                content_parts: vec![ContentPart::Text {
                    text: "Done.".to_string(),
                }],
                metadata: BTreeMap::new(),
            },
        ];
        let sub_messages = vec![
            Message {
                id: format!("{}:0", sub.id),
                session_id: sub.id.clone(),
                ordinal: 0,
                role: MessageRole::User,
                timestamp: None,
                model: None,
                content_parts: vec![ContentPart::Text {
                    text: "Find the API docs".to_string(),
                }],
                metadata: BTreeMap::new(),
            },
            Message {
                id: format!("{}:1", sub.id),
                session_id: sub.id.clone(),
                ordinal: 1,
                role: MessageRole::Assistant,
                timestamp: None,
                model: None,
                content_parts: vec![ContentPart::Text {
                    text: "Found them.".to_string(),
                }],
                metadata: BTreeMap::new(),
            },
        ];
        self.index_sessions(
            &[main.clone(), sub.clone()],
            &[
                (main.id.as_str(), main_messages),
                (sub.id.as_str(), sub_messages),
            ],
        );
        StandardIds {
            main_id: main.id,
            sub_id: sub.id,
            main_origin: MAIN_ORIGIN.to_string(),
            sub_origin: SUB_ORIGIN.to_string(),
            main_file,
            sub_file,
        }
    }

    fn selection(&self, target: AgentKind, selected: &[String]) -> MigrationSelection {
        MigrationSelection {
            source_agent: AgentKind::ClaudeCode,
            target_agent: target,
            selected_session_ids: selected.to_vec(),
        }
    }

    fn plan(&self, selected: &[String], destination: &Path) -> MigrationPlan {
        let selection = self.selection(AgentKind::OpenCode, selected);
        self.engine
            .plan(
                &selection,
                &self.source_root.to_string_lossy(),
                destination,
            )
            .unwrap()
    }

    fn populate_origin_row(&self, origin_id: &str, target_id: &str, title: &str, messages: usize) {
        let conn = Connection::open(&self.destination).unwrap();
        conn.execute(
            r#"
            INSERT INTO fake_sessions
                (id, origin_id, origin_agent, title, parent_target_id, messages, user_prompts, tool_calls)
            VALUES (?1, ?2, 'claude-code', ?3, NULL, ?4, 0, 0)
            "#,
            params![target_id, origin_id, title, messages as i64],
        )
        .unwrap();
    }
}

#[test]
fn migration_plan_closes_over_subagents_and_required_parents_without_writing() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let before_bytes = fs::read(&fixture.destination).unwrap();
    let before_jobs = fixture.engine.job_count().unwrap();

    let plan = fixture.plan(&[ids.sub_id.clone()], &fixture.destination);

    let origins: BTreeSet<String> = plan
        .sessions_to_migrate
        .iter()
        .map(|session| session.origin_id.clone())
        .collect();
    assert_eq!(
        origins,
        BTreeSet::from([ids.main_origin.clone(), ids.sub_origin.clone()])
    );
    let main = plan
        .sessions_to_migrate
        .iter()
        .find(|session| session.origin_id == ids.main_origin)
        .unwrap();
    assert_eq!(main.inclusion_reason, InclusionReason::RequiredParent);
    let sub = plan
        .sessions_to_migrate
        .iter()
        .find(|session| session.origin_id == ids.sub_origin)
        .unwrap();
    assert_eq!(sub.inclusion_reason, InclusionReason::Selected);
    assert!(
        !plan
            .issues
            .iter()
            .any(|issue| issue.severity == PlanIssueSeverity::Blocker),
        "{:?}",
        plan.issues
    );
    assert!(plan.can_execute);
    assert_eq!(plan.expected.sessions, 2);
    assert_eq!(plan.expected.tool_calls, 1);
    assert_eq!(plan.expected.user_messages, 2);
    assert_eq!(plan.expected.messages, 5);
    assert_eq!(plan.source_fingerprints.len(), 2);

    // Planning must not modify the destination or record a job.
    assert_eq!(fs::read(&fixture.destination).unwrap(), before_bytes);
    assert_eq!(fixture.engine.job_count().unwrap(), before_jobs);
}

#[test]
fn migration_execute_backs_up_migrates_verifies_and_persists() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let main_before = util::sha256_file(&ids.main_file).unwrap();
    let sub_before = util::sha256_file(&ids.sub_file).unwrap();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    assert_eq!(plan.sessions_to_migrate.len(), 2);

    let statuses: Arc<Mutex<Vec<MigrationJobStatus>>> = Arc::new(Mutex::new(Vec::new()));
    let statuses_for_cb = statuses.clone();
    let progress = move |status: MigrationJobStatus| {
        statuses_for_cb.lock().unwrap().push(status);
    };
    let report = fixture
        .engine
        .execute(
            &plan,
            &fixture.destination,
            &fixture.backup_root,
            Some(&progress),
        )
        .unwrap();

    let failing: Vec<String> = report
        .validations
        .iter()
        .filter(|result| !result.passed)
        .map(|result| format!("{}: {}", result.check, result.detail))
        .collect();
    assert_eq!(report.job.status, MigrationJobStatus::Succeeded, "{}", failing.join("\n"));
    assert!(failing.is_empty(), "{}", failing.join("\n"));
    assert_eq!(
        report
            .mappings
            .iter()
            .filter(|mapping| mapping.status == MappingStatus::Verified)
            .count(),
        2
    );
    let backup = report.backup.as_ref().expect("backup record");
    assert!(Path::new(&backup.backup_path).exists());
    assert_eq!(backup.integrity_result, "ok");
    assert_eq!(backup.sha256.len(), 64);
    assert_eq!(
        backup.sha256,
        util::sha256_file(Path::new(&backup.backup_path)).unwrap()
    );
    assert_eq!(backup.session_count, 0, "destination was empty before migration");
    assert!(report
        .validations
        .iter()
        .all(|result| result.passed || result.severity != ValidationSeverity::Error));

    let origins: BTreeSet<String> = fixture
        .access
        .origin_map(&fixture.destination)
        .unwrap()
        .into_iter()
        .map(|record| record.origin_id)
        .collect();
    assert!(origins.contains(&ids.main_origin));
    assert!(origins.contains(&ids.sub_origin));
    let sub_record = fixture
        .access
        .origin_map(&fixture.destination)
        .unwrap()
        .into_iter()
        .find(|record| record.origin_id == ids.sub_origin)
        .unwrap();
    assert_eq!(
        sub_record.parent_target_session_id.as_deref(),
        Some(fake_target_id(&ids.main_origin).as_str())
    );

    assert_eq!(util::sha256_file(&ids.main_file).unwrap(), main_before);
    assert_eq!(util::sha256_file(&ids.sub_file).unwrap(), sub_before);

    let persisted = fixture.engine.jobs(10).unwrap();
    assert_eq!(persisted.first().map(|job| job.id.as_str()), Some(report.job.id.as_str()));
    assert_eq!(persisted[0].status, MigrationJobStatus::Succeeded);
    assert_eq!(
        fixture.engine.mappings(&report.job.id).unwrap().len(),
        2,
        "mappings persisted"
    );
    assert_eq!(
        fixture
            .engine
            .validations(&report.job.id)
            .unwrap()
            .len(),
        report.validations.len()
    );
    assert_eq!(fixture.engine.backups(10).unwrap().len(), 1);
    assert_eq!(fixture.engine.backup_totals().unwrap().0, 1);
    assert!(fixture
        .engine
        .latest_verified_mapping(&ids.main_id, AgentKind::OpenCode)
        .unwrap()
        .is_some());

    let recorded = statuses.lock().unwrap().clone();
    assert!(recorded.contains(&MigrationJobStatus::BackingUp));
    assert!(recorded.contains(&MigrationJobStatus::Migrating));
    assert!(recorded.contains(&MigrationJobStatus::Verifying));
    assert_eq!(recorded.last().copied(), Some(MigrationJobStatus::Succeeded));

    let no_unexpected = report
        .validations
        .iter()
        .find(|result| result.check == "sessions.noUnexpected")
        .unwrap();
    assert!(no_unexpected.passed, "{}", no_unexpected.detail);
    assert!(
        no_unexpected.detail.starts_with("2 new session(s)"),
        "{}",
        no_unexpected.detail
    );

    // A second plan sees the copies as already migrated and is not executable.
    let second = fixture.plan(&[ids.sub_id.clone()], &fixture.destination);
    assert!(second.sessions_to_migrate.is_empty());
    assert_eq!(second.already_migrated.len(), 2);
    assert!(!second.can_execute);
    assert!(second
        .issues
        .iter()
        .any(|issue| issue.code == "all-migrated" && issue.severity == PlanIssueSeverity::Info));
    assert!(second
        .issues
        .iter()
        .any(|issue| issue.code == "stale-copy" && issue.severity == PlanIssueSeverity::Warning));

    // Verify existing finds the subagent's parent even though it is outside the selection.
    let selection = fixture.selection(AgentKind::OpenCode, &[ids.sub_id.clone()]);
    let results = fixture
        .engine
        .verify_existing(&selection, &fixture.destination)
        .unwrap();
    let link = results
        .iter()
        .find(|result| result.check == "subagents.parentLink")
        .unwrap();
    assert!(link.passed, "{}", link.detail);
    assert!(link.detail.starts_with("1 subagent(s)"), "{}", link.detail);
}

#[test]
fn migration_stale_plan_is_refused_when_destination_changes() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    let conn = Connection::open(&fixture.destination).unwrap();
    conn.execute(
        "INSERT INTO fake_sessions (id, origin_id, origin_agent, title, messages, user_prompts, tool_calls) VALUES ('other', 'other-origin', 'claude-code', 'Other', 0, 0, 0)",
        [],
    )
    .unwrap();
    drop(conn);

    let error = fixture
        .engine
        .execute(&plan, &fixture.destination, &fixture.backup_root, None)
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("The plan is out of date"), "{text}");
    assert!(text.contains("changed since the preview"), "{text}");
    assert_eq!(fixture.engine.job_count().unwrap(), 0);
}

#[test]
fn migration_stale_plan_is_refused_when_a_source_transcript_changes() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    fs::write(&ids.sub_file, b"{\"sub\":true,\"changed\":true}\n").unwrap();

    let error = fixture
        .engine
        .execute(&plan, &fixture.destination, &fixture.backup_root, None)
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("The plan is out of date"), "{text}");
    assert!(text.contains("changed since the preview"), "{text}");
    assert_eq!(fixture.engine.job_count().unwrap(), 0);
}

#[test]
fn migration_plan_reports_blockers_and_info_issues() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();

    // Nothing selected.
    let empty = fixture.plan(&[], &fixture.destination);
    assert!(empty
        .issues
        .iter()
        .any(|issue| issue.code == "nothing-selected" && issue.severity == PlanIssueSeverity::Info));
    assert!(!empty.can_execute);

    // Unknown session.
    let unknown = fixture.plan(&["claude-code:does-not-exist".to_string()], &fixture.destination);
    assert!(unknown
        .issues
        .iter()
        .any(|issue| issue.code == "unknown-session" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!unknown.can_execute);

    // Same agent.
    let same = fixture
        .engine
        .plan(
            &MigrationSelection {
                source_agent: AgentKind::OpenCode,
                target_agent: AgentKind::OpenCode,
                selected_session_ids: vec![],
            },
            &fixture.source_root.to_string_lossy(),
            &fixture.destination,
        )
        .unwrap();
    assert!(same
        .issues
        .iter()
        .any(|issue| issue.code == "same-agent" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!same.can_execute);

    // Bad Claude source root.
    let bad_root = fixture
        .engine
        .plan(
            &fixture.selection(AgentKind::OpenCode, &[ids.main_id.clone()]),
            &fixture.home.join("missing-claude").to_string_lossy(),
            &fixture.destination,
        )
        .unwrap();
    assert!(bad_root
        .issues
        .iter()
        .any(|issue| issue.code == "bad-source-root" && issue.severity == PlanIssueSeverity::Blocker));

    // Missing destination.
    let missing_destination = fixture
        .plan(&[ids.main_id.clone()], &fixture.home.join("missing.db"));
    assert!(missing_destination
        .issues
        .iter()
        .any(|issue| issue.code == "no-destination" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!missing_destination.can_execute);
    assert_eq!(missing_destination.expected, LegacyCounts::default());

    // Writer not ready suppresses in-memory preparation.
    fixture.access.ready.store(false, Ordering::SeqCst);
    let not_ready = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    assert!(not_ready
        .issues
        .iter()
        .any(|issue| issue.code == "writer-not-ready" && issue.severity == PlanIssueSeverity::Blocker));
    assert_eq!(not_ready.expected, LegacyCounts::default());
    assert!(!not_ready.can_execute);
    fixture.access.ready.store(true, Ordering::SeqCst);

    // Destination running is a warning only.
    fixture.running.lock().unwrap().push("pid 42".to_string());
    let running = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    assert!(running
        .issues
        .iter()
        .any(|issue| issue.code == "destination-running" && issue.severity == PlanIssueSeverity::Warning));
    assert!(running.can_execute);
    fixture.running.lock().unwrap().clear();
}

#[test]
fn migration_plan_blocks_duplicate_origins_and_missing_parents() {
    let fixture = Fixture::new();

    let mut first = SessionSummary::new(
        AgentKind::ClaudeCode,
        "dup".to_string(),
        "project:test".to_string(),
        "/Users/test/app".to_string(),
        "First".to_string(),
    );
    first.id = "claude-code:dup-a".to_string();
    let mut second = SessionSummary::new(
        AgentKind::ClaudeCode,
        "dup".to_string(),
        "project:test".to_string(),
        "/Users/test/app".to_string(),
        "Second".to_string(),
    );
    second.id = "claude-code:dup-b".to_string();
    fixture.index_sessions(&[first.clone(), second], &[]);
    let duplicate = fixture.plan(&[first.id.clone()], &fixture.destination);
    assert!(duplicate
        .issues
        .iter()
        .any(|issue| issue.code == "duplicate-origin" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!duplicate.can_execute);

    let mut orphan = SessionSummary::new(
        AgentKind::ClaudeCode,
        "orphan-1".to_string(),
        "project:test".to_string(),
        "/Users/test/app".to_string(),
        "Orphan".to_string(),
    );
    orphan.parent_session_id = Some("claude-code:ghost-parent".to_string());
    orphan.is_subagent = true;
    fixture.index_sessions(&[orphan.clone()], &[]);
    let missing_parent = fixture.plan(&[orphan.id.clone()], &fixture.destination);
    assert!(missing_parent
        .issues
        .iter()
        .any(|issue| issue.code == "missing-parent" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!missing_parent.can_execute);
}

#[test]
fn migration_plan_blocks_orphan_subagents_and_reports_existing_copies() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    fixture.populate_origin_row(&ids.main_origin, "fake-earlier-parent", "Earlier", 1);

    let orphan = fixture.plan(&[ids.sub_id.clone()], &fixture.destination);
    assert!(orphan
        .issues
        .iter()
        .any(|issue| issue.code == "orphan-subagent" && issue.severity == PlanIssueSeverity::Blocker));
    assert!(!orphan.can_execute);
    assert_eq!(orphan.already_migrated.len(), 1);
    assert_eq!(orphan.already_migrated[0].origin_id, ids.main_origin);
    assert!(orphan.already_migrated[0].source_is_newer);

    // Both sessions already migrated => no-op plan with all-migrated info and stale-copy warning.
    let other = Fixture::new();
    let other_ids = other.standard_sessions();
    other.populate_origin_row(&other_ids.main_origin, "fake-main", "Existing main", 1);
    other.populate_origin_row(&other_ids.sub_origin, "fake-sub", "Existing sub", 1);
    let already = other.plan(&[other_ids.main_id.clone()], &other.destination);
    assert!(already.sessions_to_migrate.is_empty());
    assert_eq!(already.already_migrated.len(), 2);
    assert!(!already.can_execute);
    assert!(already
        .issues
        .iter()
        .any(|issue| issue.code == "all-migrated" && issue.severity == PlanIssueSeverity::Info));
    assert!(already
        .issues
        .iter()
        .any(|issue| issue.code == "stale-copy" && issue.severity == PlanIssueSeverity::Warning));
}

#[test]
fn migration_failed_write_records_failed_job_and_rolls_back() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    fixture.flags.lock().unwrap().fail_apply = true;

    let statuses: Arc<Mutex<Vec<MigrationJobStatus>>> = Arc::new(Mutex::new(Vec::new()));
    let statuses_for_cb = statuses.clone();
    let result = fixture.engine.execute(
        &plan,
        &fixture.destination,
        &fixture.backup_root,
        Some(&|status| statuses_for_cb.lock().unwrap().push(status)),
    );
    let error = result.unwrap_err();
    assert!(error.to_string().contains("simulated write failure"), "{error}");

    let jobs = fixture.engine.jobs(10).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, MigrationJobStatus::Failed);
    assert!(jobs[0].summary.contains("rolled back"), "{}", jobs[0].summary);
    assert!(jobs[0].stderr_excerpt.contains("simulated write failure"));
    assert!(jobs[0].finished_at.is_some());
    assert!(jobs[0].backup_id.is_some());
    assert_eq!(fixture.engine.backups(10).unwrap().len(), 1);

    // The partial insert before the error was rolled back with the transaction.
    assert!(fixture
        .access
        .session_ids(&fixture.destination)
        .unwrap()
        .is_empty());
    let recorded = statuses.lock().unwrap().clone();
    assert!(recorded.contains(&MigrationJobStatus::BackingUp));
    assert!(recorded.contains(&MigrationJobStatus::Migrating));
    assert!(recorded.contains(&MigrationJobStatus::Failed));
    assert!(!recorded.contains(&MigrationJobStatus::Verifying));
}

#[test]
fn migration_failed_verification_records_failed_verification_job() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    fixture.flags.lock().unwrap().skip_write = true;

    let report = fixture
        .engine
        .execute(&plan, &fixture.destination, &fixture.backup_root, None)
        .unwrap();
    assert_eq!(report.job.status, MigrationJobStatus::FailedVerification);
    assert!(report.job.summary.contains("Verification found"));
    assert!(report
        .validations
        .iter()
        .any(|result| result.check == "sessions.present"
            && result.severity == ValidationSeverity::Error
            && !result.passed));
    assert!(report
        .mappings
        .iter()
        .all(|mapping| mapping.status == MappingStatus::Failed));
    let persisted = fixture.engine.jobs(10).unwrap();
    assert_eq!(persisted[0].status, MigrationJobStatus::FailedVerification);
}

#[test]
fn migration_restore_refuses_while_running_and_restores_when_closed() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    let report = fixture
        .engine
        .execute(&plan, &fixture.destination, &fixture.backup_root, None)
        .unwrap();
    let backup = report.backup.clone().unwrap();
    assert_eq!(fixture.access.session_ids(&fixture.destination).unwrap().len(), 2);
    let jobs_before = fixture.engine.job_count().unwrap();

    fixture.running.lock().unwrap().push("pid 123".to_string());
    let error = fixture
        .engine
        .restore(
            &backup.id,
            &fixture.destination,
            &fixture.backup_root,
            AgentKind::OpenCode,
        )
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("OpenCode appears to be running"), "{text}");
    assert!(text.contains("pid 123"), "{text}");
    assert_eq!(fixture.engine.job_count().unwrap(), jobs_before);
    assert_eq!(fixture.access.session_ids(&fixture.destination).unwrap().len(), 2);
    assert!(fixture
        .engine
        .backup(&backup.id)
        .unwrap()
        .unwrap()
        .restored_at
        .is_none());

    let other_agent_error = fixture
        .engine
        .restore(
            &backup.id,
            &fixture.destination,
            &fixture.backup_root,
            AgentKind::Codex,
        )
        .unwrap_err();
    assert!(
        other_agent_error
            .to_string()
            .contains("Codex appears to be running"),
        "{other_agent_error}"
    );

    fixture.running.lock().unwrap().clear();
    let restored_job = fixture
        .engine
        .restore(
            &backup.id,
            &fixture.destination,
            &fixture.backup_root,
            AgentKind::OpenCode,
        )
        .unwrap();
    assert_eq!(restored_job.status, MigrationJobStatus::Restored);
    assert_eq!(restored_job.backup_id.as_deref(), Some(backup.id.as_str()));
    assert_eq!(restored_job.selection.source_agent, AgentKind::ClaudeCode);
    assert_eq!(restored_job.selection.target_agent, AgentKind::OpenCode);
    assert!(restored_job.summary.starts_with("Restored "), "{}", restored_job.summary);
    assert!(
        restored_job
            .summary
            .contains("The state before restore is kept at "),
        "{}",
        restored_job.summary
    );
    assert!(
        fixture
            .engine
            .backup(&backup.id)
            .unwrap()
            .unwrap()
            .restored_at
            .is_some()
    );
    assert!(fixture
        .access
        .session_ids(&fixture.destination)
        .unwrap()
        .is_empty());
    assert_eq!(fixture.engine.job_count().unwrap(), jobs_before + 1);
    let latest = fixture.engine.jobs(1).unwrap();
    assert_eq!(latest[0].status, MigrationJobStatus::Restored);
    assert_eq!(
        fixture
            .access
            .integrity_check(&fixture.destination)
            .unwrap(),
        "ok"
    );

    let missing = fixture
        .engine
        .restore(
            "does-not-exist",
            &fixture.destination,
            &fixture.backup_root,
            AgentKind::OpenCode,
        )
        .unwrap_err();
    assert!(missing.to_string().contains("The backup file is missing."));
}

#[test]
fn migration_validator_reports_missing_sessions_visibility_and_parent_links() {
    let fixture = Fixture::new();
    let ids = fixture.standard_sessions();
    let plan = fixture.plan(&[ids.main_id.clone()], &fixture.destination);
    let report = fixture
        .engine
        .execute(&plan, &fixture.destination, &fixture.backup_root, None)
        .unwrap();
    let _ = report;

    let validator = MigrationValidator::new();
    let planned = PlannedSession {
        id: ids.main_id.clone(),
        origin_id: ids.main_origin.clone(),
        title: "Importer work".to_string(),
        project_path: "/Users/test/app".to_string(),
        is_subagent: false,
        parent_source_id: None,
        inclusion_reason: InclusionReason::Selected,
        expected_message_count: 3,
        expected_user_prompt_count: 1,
        expected_tool_call_count: 1,
        source_path: ids.main_file.to_string_lossy().to_string(),
    };
    let mut fingerprints = BTreeMap::new();
    fingerprints.insert(
        planned.source_path.clone(),
        util::file_fingerprint(&ids.main_file).unwrap(),
    );
    let expectations = ValidationExpectations {
        planned: vec![planned.clone()],
        already_migrated: vec![],
        pre_existing_session_ids: fixture
            .access
            .session_ids(&fixture.destination)
            .unwrap(),
        pre_existing_message_counts: BTreeMap::new(),
        source_fingerprints_before: fingerprints.clone(),
        open_code_visible_ids: None,
        source_agent: AgentKind::ClaudeCode,
        target_agent: AgentKind::OpenCode,
    };
    let outcome = validator
        .verify(
            "job-check",
            &expectations,
            &fixture.access,
            &fixture.destination,
            Utc::now(),
        )
        .unwrap();
    assert!(!outcome.has_errors(), "{:?}", outcome.results);
    assert_eq!(outcome.mappings.len(), 1);
    assert_eq!(outcome.mappings[0].status, MappingStatus::Verified);
    assert!(outcome.results.iter().any(|result| result.check == "openCode.visible"
        && result.severity == ValidationSeverity::Info
        && result.passed));

    // Visibility warning when API omits the migrated id.
    let mut hidden = expectations.clone();
    hidden.open_code_visible_ids = Some(BTreeSet::new());
    let outcome = validator
        .verify(
            "job-check",
            &hidden,
            &fixture.access,
            &fixture.destination,
            Utc::now(),
        )
        .unwrap();
    assert!(outcome.has_warnings());
    assert!(outcome
        .results
        .iter()
        .any(|result| result.check == "openCode.visible"
            && result.severity == ValidationSeverity::Warning
            && !result.passed));

    // Missing session in an empty destination yields errors and failed mapping.
    let empty = Fixture::new();
    let outcome = validator
        .verify(
            "job-check",
            &expectations,
            &empty.access,
            &empty.destination,
            Utc::now(),
        )
        .unwrap();
    assert!(outcome.has_errors());
    assert_eq!(outcome.mappings[0].status, MappingStatus::Failed);
    assert!(outcome.mappings[0].target_session_id.is_none());
    assert!(outcome
        .results
        .iter()
        .any(|result| result.check == "sessions.present" && !result.passed));

    // Source changed after planning.
    let mut changed = expectations.clone();
    let before = util::file_fingerprint(&ids.main_file).unwrap();
    changed.source_fingerprints_before = BTreeMap::from([(
        before.path.clone(),
        FileFingerprint {
            sha256: "0".repeat(64),
            ..before
        },
    )]);
    let outcome = validator
        .verify(
            "job-check",
            &changed,
            &fixture.access,
            &fixture.destination,
            Utc::now(),
        )
        .unwrap();
    assert!(outcome
        .results
        .iter()
        .any(|result| result.check == "source.unchanged" && !result.passed));
}
