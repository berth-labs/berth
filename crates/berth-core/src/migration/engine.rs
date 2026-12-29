use crate::agents::CoreResult;
use crate::db::{AppDatabase, SessionQuery, SessionSort};
use crate::environment::{AppPaths, HostEnvironment};
use crate::migration::backup::BackupManager;
use crate::migration::errors;
use crate::migration::loader::{LoadedMessages, MessageLoader};
use crate::migration::normalizer::ConversationNormalizer;
use crate::migration::process_detector::DestinationProcessDetector;
use crate::migration::repository::MigrationRepository;
use crate::migration::validator::{MigrationValidator, ValidationExpectations};
use crate::migration::visibility::OpenCodeVisibility;
use crate::migration::{
    BackupKind, DestinationAccess, MigrationCatalog, OriginRecord, WriteReceipt, WriterInput,
};
use crate::models::*;
use crate::util;
use chrono::Utc;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

type VisibilityFn = Arc<dyn Fn() -> Option<BTreeSet<String>> + Send + Sync>;
type RunningProcessesFn = Arc<dyn Fn(AgentKind) -> Vec<String> + Send + Sync>;
type MessageLoaderFn = Arc<dyn Fn(&SessionSummary, AgentKind) -> CoreResult<Vec<Message>> + Send + Sync>;

/// Orchestrates migrations between any supported pair: plan, back up, write, verify, record.
///
/// Safety rules enforced here, not in the UI:
/// 1. Planning never writes. It reads the source and the destination and builds the rows in memory.
/// 2. Execution refuses a plan whose destination or source files changed after planning.
/// 3. A verified backup is created before any write.
/// 4. Success is decided by `MigrationValidator`, reading the destination directly.
#[derive(Clone)]
pub struct MigrationEngine {
    environment: HostEnvironment,
    paths: AppPaths,
    db: AppDatabase,
    catalog: MigrationCatalog,
    repository: MigrationRepository,
    backups: BackupManager,
    validator: MigrationValidator,
    visibility: VisibilityFn,
    running_processes: RunningProcessesFn,
    message_loader: Option<MessageLoaderFn>,
}

impl MigrationEngine {
    pub fn new(
        environment: HostEnvironment,
        paths: AppPaths,
        db: AppDatabase,
        catalog: MigrationCatalog,
    ) -> Self {
        let visibility_environment = environment.clone();
        let visibility: VisibilityFn = Arc::new(move || {
            OpenCodeVisibility::visible_session_ids(&visibility_environment)
        });
        let running_processes: RunningProcessesFn =
            Arc::new(|agent| DestinationProcessDetector::running_processes(agent));
        let repository = MigrationRepository::new(db.clone());
        Self {
            environment,
            paths,
            db,
            catalog,
            repository,
            backups: BackupManager::new(),
            validator: MigrationValidator::new(),
            visibility,
            running_processes,
            message_loader: None,
        }
    }

    /// Standard production constructor using the built-in catalog.
    pub fn standard(environment: HostEnvironment, paths: AppPaths, db: AppDatabase) -> Self {
        let catalog = MigrationCatalog::standard(&environment);
        Self::new(environment, paths, db, catalog)
    }

    pub fn with_visibility<F>(mut self, visibility: F) -> Self
    where
        F: Fn() -> Option<BTreeSet<String>> + Send + Sync + 'static,
    {
        self.visibility = Arc::new(visibility);
        self
    }

    pub fn with_running_processes<F>(mut self, running_processes: F) -> Self
    where
        F: Fn(AgentKind) -> Vec<String> + Send + Sync + 'static,
    {
        self.running_processes = Arc::new(running_processes);
        self
    }

    pub fn with_message_loader<F>(mut self, message_loader: F) -> Self
    where
        F: Fn(&SessionSummary, AgentKind) -> CoreResult<Vec<Message>> + Send + Sync + 'static,
    {
        self.message_loader = Some(Arc::new(message_loader));
        self
    }

    pub fn environment(&self) -> &HostEnvironment {
        &self.environment
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn catalog(&self) -> &MigrationCatalog {
        &self.catalog
    }

    pub fn repository(&self) -> MigrationRepository {
        self.repository.clone()
    }

    pub fn writer_status(&self, destination: &Path, target: AgentKind) -> CoreResult<WriterStatus> {
        let Some(access) = self.catalog.destination(target) else {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!("No writer is registered for {}.", target.display_name()),
                writer_version: String::new(),
            });
        };
        access.writer_status(destination)
    }

    // MARK: - Repository access

    pub fn jobs(&self, limit: usize) -> CoreResult<Vec<MigrationJob>> {
        self.repository.jobs(limit)
    }

    pub fn job_count(&self) -> CoreResult<usize> {
        self.repository.job_count()
    }

    pub fn backups(&self, limit: usize) -> CoreResult<Vec<BackupRecord>> {
        self.repository.backups(limit)
    }

    pub fn backup_totals(&self) -> CoreResult<(usize, i64)> {
        self.repository.backup_totals()
    }

    pub fn backup(&self, id: &str) -> CoreResult<Option<BackupRecord>> {
        self.repository.backup(id)
    }

    pub fn validations(&self, job_id: &str) -> CoreResult<Vec<MigrationValidationResult>> {
        self.repository.validations(job_id)
    }

    pub fn mappings(&self, job_id: &str) -> CoreResult<Vec<SessionMapping>> {
        self.repository.mappings(job_id)
    }

    pub fn latest_verified_mapping(
        &self,
        source_session_id: &str,
        target_agent: AgentKind,
    ) -> CoreResult<Option<SessionMapping>> {
        self.repository
            .latest_verified_mapping(source_session_id, target_agent)
    }

    // MARK: - Planning

    pub fn plan(
        &self,
        selection: &MigrationSelection,
        source_root: &str,
        destination: &Path,
    ) -> CoreResult<MigrationPlan> {
        let mut issues: Vec<PlanIssue> = Vec::new();
        if selection.source_agent == selection.target_agent {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Blocker,
                code: "same-agent".to_string(),
                message: format!(
                    "Source and destination are both {}. Choose two different agents.",
                    selection.source_agent.display_name()
                ),
            });
        }
        if selection.source_agent == AgentKind::ClaudeCode
            && !Path::new(source_root).join("projects").exists()
        {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Blocker,
                code: "bad-source-root".to_string(),
                message: format!(
                    "{source_root} has no projects folder. Use the Claude Code home directory, the one that contains projects/."
                ),
            });
        }

        let all_sources = self.db.query_sessions(&SessionQuery {
            agent: Some(selection.source_agent),
            include_subagents: true,
            sort: SessionSort::Title,
            limit: 1_000_000,
            ..SessionQuery::default()
        })?;
        let mut sources_by_id: HashMap<String, SessionSummary> = HashMap::new();
        let mut children_by_parent: HashMap<String, Vec<String>> = HashMap::new();
        for session in &all_sources {
            sources_by_id
                .entry(session.id.clone())
                .or_insert_with(|| session.clone());
            if let Some(parent) = &session.parent_session_id {
                children_by_parent
                    .entry(parent.clone())
                    .or_default()
                    .push(session.id.clone());
            }
        }

        let selected_ids: Vec<String> = selection
            .selected_session_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut reasons: BTreeMap<String, InclusionReason> = BTreeMap::new();
        for id in &selected_ids {
            let Some(session) = sources_by_id.get(id) else {
                issues.push(PlanIssue {
                    severity: PlanIssueSeverity::Blocker,
                    code: "unknown-session".to_string(),
                    message: format!("{id} is not in the index. Refresh and select again."),
                });
                continue;
            };
            if !session.is_subagent {
                reasons.insert(id.clone(), InclusionReason::Selected);
            }
        }
        for id in &selected_ids {
            let Some(session) = sources_by_id.get(id) else {
                continue;
            };
            if !session.is_subagent {
                continue;
            }
            reasons
                .entry(id.clone())
                .or_insert(InclusionReason::Selected);
            let Some(parent) = &session.parent_session_id else {
                continue;
            };
            if !reasons.contains_key(parent) {
                if sources_by_id.contains_key(parent) {
                    reasons.insert(parent.clone(), InclusionReason::RequiredParent);
                } else {
                    issues.push(PlanIssue {
                        severity: PlanIssueSeverity::Blocker,
                        code: "missing-parent".to_string(),
                        message: format!(
                            "{} belongs to a parent session that is not in the index.",
                            session.title
                        ),
                    });
                }
            }
        }
        let parent_ids: Vec<String> = reasons.keys().cloned().collect();
        for parent_id in parent_ids {
            if let Some(children) = children_by_parent.get(&parent_id) {
                for child_id in children {
                    if !reasons.contains_key(child_id) {
                        reasons.insert(child_id.clone(), InclusionReason::SubagentOfSelected);
                    }
                }
            }
        }

        let (Some(access), Some(writer)) = (
            self.catalog.destination(selection.target_agent),
            self.catalog.writer(selection.target_agent),
        ) else {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Blocker,
                code: "no-writer".to_string(),
                message: format!(
                    "No writer is registered for {}.",
                    selection.target_agent.display_name()
                ),
            });
            return Ok(Self::empty_plan(
                selection,
                &selected_ids,
                issues,
                source_root,
                destination,
            ));
        };

        let destination_exists = destination.exists();
        let mut origin_records: Vec<OriginRecord> = Vec::new();
        let mut destination_signature = String::new();
        let mut project_ids: BTreeSet<String> = BTreeSet::new();
        if destination_exists {
            let status = access.writer_status(destination)?;
            if !status.is_ready {
                issues.push(PlanIssue {
                    severity: PlanIssueSeverity::Blocker,
                    code: "writer-not-ready".to_string(),
                    message: status.detail,
                });
            } else {
                origin_records = access.origin_map(destination)?;
                destination_signature = access.state_signature(destination)?;
                project_ids = access.existing_project_ids(destination)?;
            }
        } else {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Blocker,
                code: "no-destination".to_string(),
                message: format!(
                    "The {} store was not found at {}.",
                    selection.target_agent.display_name(),
                    destination.to_string_lossy()
                ),
            });
        }
        let mut any_by_origin: HashMap<String, OriginRecord> = HashMap::new();
        for record in origin_records {
            any_by_origin
                .entry(record.origin_id.clone())
                .or_insert(record);
        }

        let mut reason_items: Vec<(String, InclusionReason)> = reasons.into_iter().collect();
        reason_items.sort_by(|(left_id, _), (right_id, _)| {
            let left = sources_by_id.get(left_id);
            let right = sources_by_id.get(right_id);
            let left_key = (
                left.map(|session| session.project_path.as_str()).unwrap_or(""),
                left.map(|session| session.title.as_str()).unwrap_or(""),
            );
            let right_key = (
                right.map(|session| session.project_path.as_str()).unwrap_or(""),
                right.map(|session| session.title.as_str()).unwrap_or(""),
            );
            left_key.cmp(&right_key)
        });

        let mut to_migrate: Vec<PlannedSession> = Vec::new();
        let mut already_migrated: Vec<AlreadyMigratedSession> = Vec::new();
        for (id, reason) in reason_items {
            let Some(session) = sources_by_id.get(&id) else {
                continue;
            };
            if let Some(existing) = any_by_origin.get(&session.original_id) {
                let target_count = access
                    .counts(&existing.target_session_id, destination)
                    .map(|counts| counts.messages)
                    .unwrap_or(0);
                let source_count = session.message_count;
                already_migrated.push(AlreadyMigratedSession {
                    id: id.clone(),
                    origin_id: session.original_id.clone(),
                    title: session.title.clone(),
                    target_session_id: existing.target_session_id.clone(),
                    source_message_count: source_count,
                    target_message_count: target_count,
                    source_is_newer: source_count > target_count,
                });
            } else {
                to_migrate.push(PlannedSession {
                    id: id.clone(),
                    origin_id: session.original_id.clone(),
                    title: session.title.clone(),
                    project_path: session.project_path.clone(),
                    is_subagent: session.is_subagent,
                    parent_source_id: session.parent_session_id.clone(),
                    inclusion_reason: reason,
                    expected_message_count: session.message_count,
                    expected_user_prompt_count: metadata_count(&session.metadata, "userPromptCount"),
                    expected_tool_call_count: session.tool_call_count,
                    source_path: session.source_path.clone().unwrap_or_default(),
                });
            }
        }

        let mut source_counts: HashMap<String, usize> = HashMap::new();
        for session in &all_sources {
            *source_counts.entry(session.original_id.clone()).or_insert(0) += 1;
        }
        for session in &to_migrate {
            if source_counts.get(&session.origin_id).copied().unwrap_or(0) > 1 {
                issues.push(PlanIssue {
                    severity: PlanIssueSeverity::Blocker,
                    code: "duplicate-origin".to_string(),
                    message: format!(
                        "{} has the same id ({}) as another transcript. The session would be written ambiguously. Resolve the duplicate first.",
                        session.title, session.origin_id
                    ),
                });
            }
        }

        let migrated_parent_origins: BTreeSet<String> = already_migrated
            .iter()
            .map(|session| session.origin_id.clone())
            .collect();
        for session in to_migrate.iter().filter(|session| session.is_subagent) {
            let Some(parent) = &session.parent_source_id else {
                continue;
            };
            if migrated_parent_origins.contains(&MigrationValidator::origin_id_from_composite_id(parent)) {
                issues.push(PlanIssue {
                    severity: PlanIssueSeverity::Blocker,
                    code: "orphan-subagent".to_string(),
                    message: format!(
                        "{} would be written without its parent link, because its parent already exists in {} from an earlier run. Migrate these subagents with a fresh parent in a separate run or leave them out.",
                        session.title,
                        selection.target_agent.display_name()
                    ),
                });
            }
        }

        for session in already_migrated.iter().filter(|session| session.source_is_newer) {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Warning,
                code: "stale-copy".to_string(),
                message: format!(
                    "{} has {} messages in {} but only {} in {}. Existing copies are never updated, so the copy stays as it is.",
                    session.title,
                    session.source_message_count,
                    selection.source_agent.display_name(),
                    session.target_message_count,
                    selection.target_agent.display_name()
                ),
            });
        }
        if to_migrate.is_empty() && !already_migrated.is_empty() {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Info,
                code: "all-migrated".to_string(),
                message: format!(
                    "Every selected session is already in {}. Nothing will be written.",
                    selection.target_agent.display_name()
                ),
            });
        }
        if selected_ids.is_empty() {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Info,
                code: "nothing-selected".to_string(),
                message: "Select at least one session.".to_string(),
            });
        }

        let running = (self.running_processes)(selection.target_agent);
        if !running.is_empty() {
            issues.push(PlanIssue {
                severity: PlanIssueSeverity::Warning,
                code: "destination-running".to_string(),
                message: format!(
                    "{} is running ({}). It may write to the store during migration. Berth backs up first and verifies afterwards.",
                    selection.target_agent.display_name(),
                    running.join("; ")
                ),
            });
        }

        let mut source_fingerprints: BTreeMap<String, FileFingerprint> = BTreeMap::new();
        for session in &to_migrate {
            if session.source_path.is_empty()
                || source_fingerprints.contains_key(&session.source_path)
            {
                continue;
            }
            let path = Path::new(&session.source_path);
            if path.exists() {
                let fingerprint = util::file_fingerprint(path)?;
                source_fingerprints.insert(session.source_path.clone(), fingerprint);
            }
        }

        let mut expected = LegacyCounts::default();
        let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
        if !to_migrate.is_empty()
            && issues
                .iter()
                .all(|issue| issue.code != "writer-not-ready" && issue.code != "no-destination")
        {
            let inputs = self.build_inputs(
                &to_migrate,
                &already_migrated,
                selection.source_agent,
                access.as_ref(),
            )?;
            // Recompute prompt and tool counts from the conversation so every source uses the same rule.
            for index in 0..to_migrate.len() {
                if let Some(input) = inputs
                    .iter()
                    .find(|input| input.session.id == to_migrate[index].id)
                {
                    let normalized = ConversationNormalizer::normalize(&input.messages);
                    to_migrate[index].expected_user_prompt_count = normalized.user_prompt_count;
                    to_migrate[index].expected_tool_call_count = normalized.tool_call_count;
                    to_migrate[index].expected_message_count = normalized.turns.len();
                }
            }
            let prepared = writer.prepare(&inputs, destination, &project_ids)?;
            expected = prepared.counts;
            skipped = prepared.skipped;
        }

        let can_execute = !to_migrate.is_empty()
            && !issues
                .iter()
                .any(|issue| issue.severity == PlanIssueSeverity::Blocker);

        Ok(MigrationPlan {
            id: Uuid::new_v4().to_string(),
            created_at: Utc::now(),
            selection: MigrationSelection {
                source_agent: selection.source_agent,
                target_agent: selection.target_agent,
                selected_session_ids: selected_ids,
            },
            sessions_to_migrate: to_migrate,
            already_migrated,
            issues,
            source_root: source_root.to_string(),
            destination_database: destination.to_string_lossy().to_string(),
            destination_signature,
            source_fingerprints,
            expected,
            skipped,
            can_execute,
        })
    }

    // MARK: - Execution

    pub fn execute(
        &self,
        plan: &MigrationPlan,
        destination: &Path,
        backup_root: &Path,
        progress: Option<&dyn Fn(MigrationJobStatus)>,
    ) -> CoreResult<MigrationReport> {
        let blockers: Vec<String> = plan
            .issues
            .iter()
            .filter(|issue| issue.severity == PlanIssueSeverity::Blocker)
            .map(|issue| issue.message.clone())
            .collect();
        if !plan.can_execute {
            return Err(errors::plan_blocked(&blockers));
        }
        let (Some(access), Some(writer)) = (
            self.catalog.destination(plan.selection.target_agent),
            self.catalog.writer(plan.selection.target_agent),
        ) else {
            return Err(errors::writer_not_ready(format!(
                "No writer is registered for {}.",
                plan.selection.target_agent.display_name()
            )));
        };
        let preferences = self.db.load_preferences()?;

        if access.state_signature(destination)? != plan.destination_signature {
            return Err(errors::plan_stale(format!(
                "The {} store changed since the preview.",
                plan.selection.target_agent.display_name()
            )));
        }
        for (path, before) in &plan.source_fingerprints {
            let current = util::sha256_file(Path::new(path))?;
            if current != before.sha256 {
                let name = Path::new(path)
                    .file_name()
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                return Err(errors::plan_stale(format!(
                    "{name} changed since the preview."
                )));
            }
        }

        let target_display = plan.selection.target_agent.display_name();
        let mut job = MigrationJob {
            id: Uuid::new_v4().to_string(),
            created_at: Utc::now(),
            finished_at: None,
            status: MigrationJobStatus::BackingUp,
            selection: plan.selection.clone(),
            plan_id: plan.id.clone(),
            session_count: plan.sessions_to_migrate.len(),
            writer_version: Some(writer.writer_version()),
            operation: String::new(),
            stdout_excerpt: String::new(),
            stderr_excerpt: String::new(),
            backup_id: None,
            summary: format!("Creating a verified backup of the {target_display} store."),
        };
        self.repository.save_job(&job)?;
        if let Some(callback) = progress {
            callback(MigrationJobStatus::BackingUp);
        }

        let backup_kind = access.backup_kind(destination);
        let backup = match self.backups.create_backup(
            &backup_kind,
            backup_root,
            Some(&job.id),
            "pre-migration",
            Utc::now(),
        ) {
            Ok(backup) => backup,
            Err(error) => {
                job.status = MigrationJobStatus::Failed;
                job.finished_at = Some(Utc::now());
                job.summary = format!("Backup failed, so nothing was written. {error}");
                self.repository.save_job(&job)?;
                return Err(error);
            }
        };
        self.repository.save_backup(&backup)?;
        job.backup_id = Some(backup.id.clone());
        let _ = self
            .backups
            .prune(backup_root, preferences.backup_retention_count as usize);

        job.status = MigrationJobStatus::Migrating;
        job.summary = format!(
            "Writing {} session(s) to {target_display}.",
            plan.sessions_to_migrate.len()
        );
        self.repository.save_job(&job)?;
        if let Some(callback) = progress {
            callback(MigrationJobStatus::Migrating);
        }

        let inputs = self.build_inputs(
            &plan.sessions_to_migrate,
            &plan.already_migrated,
            plan.selection.source_agent,
            access.as_ref(),
        )?;
        let existing_projects = access.existing_project_ids(destination)?;
        let prepared = writer.prepare(&inputs, destination, &existing_projects)?;
        let session_ids_before_write = access.session_ids(destination)?;

        let apply_result: CoreResult<WriteReceipt> = (|| {
            let receipt = writer.apply(&prepared, destination)?;
            self.backups
                .record_created_paths(&receipt.created_paths, &backup)?;
            Ok(receipt)
        })();
        match apply_result {
            Ok(_receipt) => {
                job.operation = format!(
                    "Wrote {} session(s), {} message(s), {} part(s), {} new project(s).",
                    prepared.counts.sessions,
                    prepared.counts.messages,
                    prepared.counts.parts,
                    prepared.counts.projects
                );
            }
            Err(error) => {
                job.status = MigrationJobStatus::Failed;
                job.finished_at = Some(Utc::now());
                job.stderr_excerpt = Self::excerpt(&error.to_string(), 8_000);
                job.summary = format!(
                    "The write was rolled back, so {target_display} is unchanged. {error}"
                );
                self.repository.save_job(&job)?;
                if let Some(callback) = progress {
                    callback(MigrationJobStatus::Failed);
                }
                return Err(error);
            }
        }

        job.status = MigrationJobStatus::Verifying;
        job.summary = "Verifying the written sessions against the destination.".to_string();
        self.repository.save_job(&job)?;
        if let Some(callback) = progress {
            callback(MigrationJobStatus::Verifying);
        }

        let visible = if plan.selection.target_agent == AgentKind::OpenCode {
            (self.visibility)()
        } else {
            None
        };
        let mut pre_existing_message_counts: BTreeMap<String, usize> = BTreeMap::new();
        for existing in &plan.already_migrated {
            pre_existing_message_counts.insert(
                existing.target_session_id.clone(),
                existing.target_message_count,
            );
        }
        let expectations = ValidationExpectations {
            planned: plan.sessions_to_migrate.clone(),
            already_migrated: plan.already_migrated.clone(),
            pre_existing_session_ids: session_ids_before_write,
            pre_existing_message_counts,
            source_fingerprints_before: plan.source_fingerprints.clone(),
            open_code_visible_ids: visible,
            source_agent: plan.selection.source_agent,
            target_agent: plan.selection.target_agent,
        };
        let mut outcome = self.validator.verify(
            &job.id,
            &expectations,
            access.as_ref(),
            destination,
            Utc::now(),
        )?;
        outcome.results.push(Self::skipped_records_result(
            &job.id,
            &plan.skipped,
            plan.selection.target_agent,
            plan.selection.source_agent,
        ));

        let verified = outcome
            .mappings
            .iter()
            .filter(|mapping| mapping.status == MappingStatus::Verified)
            .count();
        let failed_errors = outcome
            .results
            .iter()
            .filter(|result| {
                result.severity == ValidationSeverity::Error && !result.passed
            })
            .count();
        let has_warnings = outcome.has_warnings();
        let mut mappings = outcome.mappings;
        let mapping_now = Utc::now();
        for existing in &plan.already_migrated {
            mappings.push(SessionMapping {
                id: Uuid::new_v4().to_string(),
                job_id: job.id.clone(),
                source_agent: plan.selection.source_agent,
                source_session_id: existing.id.clone(),
                target_agent: plan.selection.target_agent,
                target_session_id: Some(existing.target_session_id.clone()),
                status: MappingStatus::Verified,
                verified_at: Some(mapping_now),
            });
        }
        self.repository.save_mappings(&mappings)?;
        self.repository.save_validations(&outcome.results)?;

        let total = plan.sessions_to_migrate.len();
        if failed_errors > 0 {
            job.status = MigrationJobStatus::FailedVerification;
            job.summary = format!(
                "Verification found {failed_errors} error(s). {verified} of {total} session(s) verified. Restore the backup if the result is not usable."
            );
        } else if has_warnings {
            job.status = MigrationJobStatus::SucceededWithWarnings;
            job.summary = format!(
                "{verified} of {total} session(s) verified, with warnings. {}",
                job.operation
            );
        } else {
            job.status = MigrationJobStatus::Succeeded;
            job.summary = if plan.sessions_to_migrate.is_empty() {
                "No new sessions were needed.".to_string()
            } else {
                format!(
                    "{verified} session(s) written and verified. {}",
                    job.operation
                )
            };
        }
        job.finished_at = Some(Utc::now());
        self.repository.save_job(&job)?;
        if let Some(callback) = progress {
            callback(job.status);
        }

        Ok(MigrationReport {
            job,
            mappings,
            validations: outcome.results,
            backup: Some(backup),
            publish_warning: None,
        })
    }

    pub fn verify_existing(
        &self,
        selection: &MigrationSelection,
        destination: &Path,
    ) -> CoreResult<Vec<MigrationValidationResult>> {
        let Some(access) = self.catalog.destination(selection.target_agent) else {
            return Err(errors::writer_not_ready(format!(
                "No destination reader is registered for {}.",
                selection.target_agent.display_name()
            )));
        };
        let all_sources = self.db.query_sessions(&SessionQuery {
            agent: Some(selection.source_agent),
            include_subagents: true,
            sort: SessionSort::Title,
            limit: 1_000_000,
            ..SessionQuery::default()
        })?;
        let selected: Vec<SessionSummary> = all_sources
            .into_iter()
            .filter(|session| selection.selected_session_ids.contains(&session.id))
            .collect();
        let origin_records = access.origin_map(destination)?;
        let mut origins: BTreeMap<String, OriginRecord> = BTreeMap::new();
        for record in origin_records {
            origins
                .entry(record.origin_id.clone())
                .or_insert(record);
        }

        let mut planned: Vec<PlannedSession> = Vec::new();
        let mut fingerprints: BTreeMap<String, FileFingerprint> = BTreeMap::new();
        let mut pre_counts: BTreeMap<String, usize> = BTreeMap::new();
        for session in &selected {
            let Some(existing) = origins.get(&session.original_id) else {
                continue;
            };
            let counts = access.counts(&existing.target_session_id, destination)?;
            pre_counts.insert(existing.target_session_id.clone(), counts.messages);
            let mut prompt_count = metadata_count(&session.metadata, "userPromptCount");
            let mut tool_count = session.tool_call_count;
            let mut message_count = session.message_count;
            if let Some(loaded) = self.load_messages(session, selection.source_agent)? {
                let normalized = ConversationNormalizer::normalize(&loaded.messages);
                prompt_count = normalized.user_prompt_count;
                tool_count = normalized.tool_call_count;
                message_count = normalized.turns.len();
            }
            planned.push(PlannedSession {
                id: session.id.clone(),
                origin_id: session.original_id.clone(),
                title: session.title.clone(),
                project_path: session.project_path.clone(),
                is_subagent: session.is_subagent,
                parent_source_id: session.parent_session_id.clone(),
                inclusion_reason: InclusionReason::Selected,
                expected_message_count: message_count,
                expected_user_prompt_count: prompt_count,
                expected_tool_call_count: tool_count,
                source_path: session.source_path.clone().unwrap_or_default(),
            });
            if let Some(path) = &session.source_path {
                if !fingerprints.contains_key(path) && Path::new(path).exists() {
                    fingerprints.insert(path.clone(), util::file_fingerprint(Path::new(path))?);
                }
            }
        }

        let visible = if selection.target_agent == AgentKind::OpenCode {
            (self.visibility)()
        } else {
            None
        };
        let expectations = ValidationExpectations {
            planned,
            already_migrated: Vec::new(),
            pre_existing_session_ids: access.session_ids(destination)?,
            pre_existing_message_counts: pre_counts,
            source_fingerprints_before: fingerprints,
            open_code_visible_ids: visible,
            source_agent: selection.source_agent,
            target_agent: selection.target_agent,
        };
        let outcome = self.validator.verify(
            "verify-existing",
            &expectations,
            access.as_ref(),
            destination,
            Utc::now(),
        )?;
        Ok(outcome.results)
    }

    pub fn restore(
        &self,
        backup_id: &str,
        destination: &Path,
        backup_root: &Path,
        target: AgentKind,
    ) -> CoreResult<MigrationJob> {
        let Some(record) = self.repository.backup(backup_id)? else {
            return Err(errors::backup_not_found());
        };
        let running = (self.running_processes)(target);
        if !running.is_empty() {
            if target == AgentKind::OpenCode {
                return Err(errors::open_code_running(&running));
            }
            return Err(errors::destination_running(
                target.display_name(),
                &running,
            ));
        }
        let Some(access) = self.catalog.destination(target) else {
            return Err(errors::writer_not_ready(format!(
                "No destination is registered for {}.",
                target.display_name()
            )));
        };

        let kind = access.backup_kind(destination);
        let pre_restore = self.backups.create_backup(
            &kind,
            backup_root,
            None,
            "pre-restore",
            Utc::now(),
        )?;
        match &kind {
            BackupKind::Sqlite(_) => {
                self.backups
                    .restore(Path::new(&record.backup_path), destination)?;
            }
            BackupKind::Files { root, index_files } => {
                self.backups.restore_files(
                    Path::new(&record.backup_path),
                    root,
                    index_files,
                )?;
            }
        }

        let mut restored = record.clone();
        restored.restored_at = Some(Utc::now());
        self.repository.save_backup(&restored)?;

        let now = Utc::now();
        let restored_name = Path::new(&record.backup_path)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| record.backup_path.clone());
        let job = MigrationJob {
            id: Uuid::new_v4().to_string(),
            created_at: now,
            finished_at: Some(now),
            status: MigrationJobStatus::Restored,
            selection: MigrationSelection {
                source_agent: AgentKind::ClaudeCode,
                target_agent: target,
                selected_session_ids: Vec::new(),
            },
            plan_id: String::new(),
            session_count: 0,
            writer_version: self
                .catalog
                .writer(target)
                .map(|writer| writer.writer_version()),
            operation: String::new(),
            stdout_excerpt: String::new(),
            stderr_excerpt: String::new(),
            backup_id: Some(record.id.clone()),
            summary: format!(
                "Restored {restored_name}. The state before restore is kept at {}.",
                pre_restore.backup_path
            ),
        };
        self.repository.save_job(&job)?;
        Ok(job)
    }

    // MARK: - Helpers

    fn load_messages(
        &self,
        session: &SessionSummary,
        source: AgentKind,
    ) -> CoreResult<Option<LoadedMessages>> {
        if let Some(loader) = &self.message_loader {
            let messages = loader(session, source)?;
            return Ok(Some(LoadedMessages {
                messages,
                issues: Vec::new(),
            }));
        }
        let Some(parser) = self.catalog.adapters.adapter(source) else {
            return Ok(None);
        };
        Ok(Some(MessageLoader::all(session, parser)?))
    }

    fn build_inputs(
        &self,
        sessions: &[PlannedSession],
        already_migrated: &[AlreadyMigratedSession],
        source: AgentKind,
        destination: &dyn DestinationAccess,
    ) -> CoreResult<Vec<WriterInput>> {
        if self.message_loader.is_none() && self.catalog.adapters.adapter(source).is_none() {
            return Err(errors::plan_stale(format!(
                "No parser is registered for {}.",
                source.display_name()
            )));
        }
        let planned_origins: BTreeSet<String> = sessions
            .iter()
            .map(|session| session.origin_id.clone())
            .collect();
        let mut existing_by_origin: HashMap<String, String> = HashMap::new();
        for existing in already_migrated {
            existing_by_origin
                .entry(existing.origin_id.clone())
                .or_insert_with(|| existing.target_session_id.clone());
        }
        let mut inputs: Vec<WriterInput> = Vec::new();
        for planned in sessions {
            let Some(summary) = self.db.session(&planned.id)? else {
                return Err(errors::plan_stale(format!(
                    "{} is no longer in the index. Refresh and plan again.",
                    planned.title
                )));
            };
            let Some(loaded) = self.load_messages(&summary, source)? else {
                return Err(errors::plan_stale(format!(
                    "No parser is registered for {}.",
                    source.display_name()
                )));
            };
            let mut parent_id: Option<String> = None;
            if let Some(parent) = &planned.parent_source_id {
                let parent_origin = MigrationValidator::origin_id_from_composite_id(parent);
                if planned_origins.contains(&parent_origin) {
                    parent_id = Some(destination.target_session_id(source, &parent_origin));
                } else {
                    parent_id = existing_by_origin.get(&parent_origin).cloned();
                }
            }
            inputs.push(WriterInput {
                session: summary,
                messages: loaded.messages,
                parent_target_id: parent_id,
            });
        }
        Ok(inputs)
    }

    fn empty_plan(
        selection: &MigrationSelection,
        selected_ids: &[String],
        issues: Vec<PlanIssue>,
        source_root: &str,
        destination: &Path,
    ) -> MigrationPlan {
        MigrationPlan {
            id: Uuid::new_v4().to_string(),
            created_at: Utc::now(),
            selection: MigrationSelection {
                source_agent: selection.source_agent,
                target_agent: selection.target_agent,
                selected_session_ids: selected_ids.to_vec(),
            },
            sessions_to_migrate: Vec::new(),
            already_migrated: Vec::new(),
            issues,
            source_root: source_root.to_string(),
            destination_database: destination.to_string_lossy().to_string(),
            destination_signature: String::new(),
            source_fingerprints: BTreeMap::new(),
            expected: LegacyCounts::default(),
            skipped: BTreeMap::new(),
            can_execute: false,
        }
    }

    pub fn skipped_records_result(
        job_id: &str,
        skipped: &BTreeMap<String, usize>,
        target: AgentKind,
        source: AgentKind,
    ) -> MigrationValidationResult {
        let total: usize = skipped.values().sum();
        let detail = if total == 0 {
            "Every conversation record was mapped.".to_string()
        } else {
            let parts: Vec<String> = skipped
                .iter()
                .map(|(key, value)| format!("{value} {key}"))
                .collect();
            format!(
                "Not written because {} has no equivalent: {}. They remain in the {} source.",
                target.display_name(),
                parts.join(", "),
                source.display_name()
            )
        };
        MigrationValidationResult {
            id: Uuid::new_v4().to_string(),
            job_id: job_id.to_string(),
            check: "records.unmapped".to_string(),
            severity: ValidationSeverity::Warning,
            passed: total == 0,
            detail,
        }
    }

    pub fn excerpt(text: &str, limit: usize) -> String {
        let char_count = text.chars().count();
        if char_count <= limit {
            text.to_string()
        } else {
            text.chars().skip(char_count - limit).collect()
        }
    }
}

fn metadata_count(metadata: &BTreeMap<String, Value>, key: &str) -> usize {
    let Some(value) = metadata.get(key) else {
        return 0;
    };
    if let Some(number) = value.as_u64() {
        return number as usize;
    }
    if let Some(number) = value.as_i64() {
        return if number >= 0 { number as usize } else { 0 };
    }
    if let Some(number) = value.as_f64() {
        return if number >= 0.0 { number as usize } else { 0 };
    }
    0
}
