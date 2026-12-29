use crate::agents::CoreResult;
use crate::migration::{DestinationAccess, OriginRecord};
use crate::models::*;
use crate::util;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use uuid::Uuid;

/// Verifies a migration by reading the destination directly. Process output never decides success.
#[derive(Debug, Clone, Copy, Default)]
pub struct MigrationValidator;

#[derive(Debug, Clone)]
pub struct ValidationExpectations {
    pub planned: Vec<PlannedSession>,
    pub already_migrated: Vec<AlreadyMigratedSession>,
    pub pre_existing_session_ids: BTreeSet<String>,
    pub pre_existing_message_counts: BTreeMap<String, usize>,
    pub source_fingerprints_before: BTreeMap<String, FileFingerprint>,
    pub open_code_visible_ids: Option<BTreeSet<String>>,
    pub source_agent: AgentKind,
    pub target_agent: AgentKind,
}

pub type Expectations = ValidationExpectations;

#[derive(Debug, Clone)]
pub struct ValidationOutcome {
    pub results: Vec<MigrationValidationResult>,
    pub mappings: Vec<SessionMapping>,
}

impl ValidationOutcome {
    pub fn has_errors(&self) -> bool {
        self.results
            .iter()
            .any(|result| result.severity == ValidationSeverity::Error && !result.passed)
    }

    pub fn has_warnings(&self) -> bool {
        self.results
            .iter()
            .any(|result| result.severity == ValidationSeverity::Warning && !result.passed)
    }
}

impl MigrationValidator {
    pub fn new() -> Self {
        Self
    }

    pub fn verify(
        &self,
        job_id: &str,
        expectations: &ValidationExpectations,
        destination: &dyn DestinationAccess,
        store: &Path,
        now: DateTime<Utc>,
    ) -> CoreResult<ValidationOutcome> {
        let mut results: Vec<MigrationValidationResult> = Vec::new();
        let mut record = |check: &str, severity: ValidationSeverity, passed: bool, detail: String| {
            results.push(MigrationValidationResult {
                id: Uuid::new_v4().to_string(),
                job_id: job_id.to_string(),
                check: check.to_string(),
                severity,
                passed,
                detail,
            });
        };

        let integrity = destination
            .integrity_check(store)
            .unwrap_or_else(|_| "unreadable".to_string());
        record(
            "database.integrity",
            ValidationSeverity::Error,
            integrity == "ok",
            format!("Integrity check returned {integrity}."),
        );

        let mut changed_sources: Vec<String> = Vec::new();
        for (path, before) in &expectations.source_fingerprints_before {
            let after = util::sha256_file(Path::new(path)).ok();
            if after.as_deref() != Some(before.sha256.as_str()) {
                let name = Path::new(path)
                    .file_name()
                    .map(|value| value.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                changed_sources.push(name);
            }
        }
        let unchanged_detail = if changed_sources.is_empty() {
            format!(
                "{} source file(s) are byte-identical to the plan.",
                expectations.source_fingerprints_before.len()
            )
        } else {
            format!(
                "These source files changed during migration: {}.",
                changed_sources.join(", ")
            )
        };
        record(
            "source.unchanged",
            ValidationSeverity::Error,
            changed_sources.is_empty(),
            unchanged_detail,
        );

        let origin_records = destination.origin_map(store)?;
        let mut by_origin: BTreeMap<String, OriginRecord> = BTreeMap::new();
        for record_item in origin_records {
            by_origin
                .entry(record_item.origin_id.clone())
                .or_insert(record_item);
        }
        let current_ids = destination.session_ids(store)?;
        let new_ids: BTreeSet<String> = current_ids
            .difference(&expectations.pre_existing_session_ids)
            .cloned()
            .collect();
        let planned_origin_ids: BTreeSet<String> = expectations
            .planned
            .iter()
            .map(|session| session.origin_id.clone())
            .collect();

        let mut target_id_by_origin: BTreeMap<String, String> = BTreeMap::new();
        for session in &expectations.planned {
            if let Some(record_item) = by_origin.get(&session.origin_id) {
                target_id_by_origin.insert(
                    session.origin_id.clone(),
                    record_item.target_session_id.clone(),
                );
            }
        }
        for session in &expectations.already_migrated {
            if let Some(record_item) = by_origin.get(&session.origin_id) {
                target_id_by_origin.insert(
                    session.origin_id.clone(),
                    record_item.target_session_id.clone(),
                );
            }
        }

        let missing: Vec<String> = expectations
            .planned
            .iter()
            .filter(|session| !target_id_by_origin.contains_key(&session.origin_id))
            .map(|session| session.title.clone())
            .collect();
        let missing_detail = if missing.is_empty() {
            format!(
                "All {} planned sessions exist in {} with their origin.",
                expectations.planned.len(),
                expectations.target_agent.display_name()
            )
        } else {
            format!(
                "Missing from {}: {}.",
                expectations.target_agent.display_name(),
                missing.join("; ")
            )
        };
        record(
            "sessions.present",
            ValidationSeverity::Error,
            missing.is_empty(),
            missing_detail,
        );

        let expected_new: BTreeSet<String> = target_id_by_origin
            .iter()
            .filter(|(origin, target_id)| {
                planned_origin_ids.contains(*origin)
                    && !expectations.pre_existing_session_ids.contains(*target_id)
            })
            .map(|(_, target_id)| target_id.clone())
            .collect();
        let unexpected: BTreeSet<String> = new_ids.difference(&expected_new).cloned().collect();
        let unexpected_detail = if unexpected.is_empty() {
            format!(
                "{} new session(s) appeared, all of them planned.",
                new_ids.len()
            )
        } else {
            format!(
                "{} session(s) appeared that were not in the plan.",
                unexpected.len()
            )
        };
        record(
            "sessions.noUnexpected",
            ValidationSeverity::Error,
            unexpected.is_empty(),
            unexpected_detail,
        );

        let mut session_ok: BTreeMap<String, bool> = BTreeMap::new();
        for session in &expectations.planned {
            session_ok.insert(
                session.id.clone(),
                target_id_by_origin.contains_key(&session.origin_id),
            );
        }

        let mut orphaned: Vec<String> = Vec::new();
        let mut parent_checked = 0usize;
        for session in expectations.planned.iter().filter(|session| session.is_subagent) {
            let Some(parent_source) = &session.parent_source_id else {
                continue;
            };
            if !target_id_by_origin.contains_key(&session.origin_id) {
                continue;
            }
            parent_checked += 1;
            let parent_origin = Self::origin_id_from_composite_id(parent_source);
            let parent_target_id = target_id_by_origin
                .get(&parent_origin)
                .cloned()
                .or_else(|| {
                    by_origin
                        .get(&parent_origin)
                        .map(|record_item| record_item.target_session_id.clone())
                });
            let stored_parent = by_origin
                .get(&session.origin_id)
                .and_then(|record_item| record_item.parent_target_session_id.clone());
            if parent_target_id.is_none() || stored_parent != parent_target_id {
                orphaned.push(session.title.clone());
                session_ok.insert(session.id.clone(), false);
            }
        }
        let orphan_detail = if orphaned.is_empty() {
            format!("{parent_checked} subagent(s) are linked to their parent session.")
        } else {
            format!("Subagents without a parent link: {}.", orphaned.join("; "))
        };
        record(
            "subagents.parentLink",
            ValidationSeverity::Error,
            orphaned.is_empty(),
            orphan_detail,
        );

        let mut empty: Vec<String> = Vec::new();
        let mut prompt_mismatch: Vec<String> = Vec::new();
        let mut tool_mismatch: Vec<String> = Vec::new();
        let mut total_notes: Vec<String> = Vec::new();
        let mut checked_counts = 0usize;
        for session in &expectations.planned {
            let Some(target_id) = target_id_by_origin.get(&session.origin_id) else {
                continue;
            };
            let counts = destination.counts(target_id, store)?;
            checked_counts += 1;
            if session.expected_message_count > 0 && counts.messages == 0 {
                empty.push(session.title.clone());
                session_ok.insert(session.id.clone(), false);
            }
            if counts.user_prompts != session.expected_user_prompt_count {
                prompt_mismatch.push(format!(
                    "{} ({} of {})",
                    session.title, counts.user_prompts, session.expected_user_prompt_count
                ));
            }
            if session.expected_tool_call_count != counts.tool_calls {
                tool_mismatch.push(format!(
                    "{} ({} of {})",
                    session.title, counts.tool_calls, session.expected_tool_call_count
                ));
            }
            total_notes.push(format!(
                "{}: {} rows for {} grouped messages",
                session.title, counts.messages, session.expected_message_count
            ));
        }
        let empty_detail = if empty.is_empty() {
            format!("{checked_counts} migrated session(s) contain messages.")
        } else {
            format!("No messages were written for: {}.", empty.join("; "))
        };
        record(
            "messages.present",
            ValidationSeverity::Error,
            empty.is_empty(),
            empty_detail,
        );
        let prompt_detail = if prompt_mismatch.is_empty() {
            "User prompts match the source for every migrated session.".to_string()
        } else {
            format!("User prompt counts differ: {}.", prompt_mismatch.join("; "))
        };
        record(
            "messages.userPrompts",
            ValidationSeverity::Warning,
            prompt_mismatch.is_empty(),
            prompt_detail,
        );
        record(
            "messages.total",
            ValidationSeverity::Info,
            true,
            format!(
                "Row counts (informational): {}. Assistant turns are grouped per response, so totals are not compared.",
                total_notes.join("; ")
            ),
        );
        let tool_detail = if tool_mismatch.is_empty() {
            "Tool-call counts match the source for every migrated session.".to_string()
        } else {
            format!("Tool-call counts differ: {}.", tool_mismatch.join("; "))
        };
        record(
            "toolCalls.parity",
            ValidationSeverity::Warning,
            tool_mismatch.is_empty(),
            tool_detail,
        );

        let mut changed_existing: Vec<String> = Vec::new();
        for session in &expectations.already_migrated {
            let Some(target_id) = target_id_by_origin.get(&session.origin_id) else {
                continue;
            };
            let now_count = destination.counts(target_id, store)?.messages;
            if let Some(before) = expectations.pre_existing_message_counts.get(target_id) {
                if *before != now_count {
                    changed_existing.push(session.title.clone());
                }
            }
        }
        let existing_detail = if changed_existing.is_empty() {
            format!(
                "{} existing copies were not modified.",
                expectations.already_migrated.len()
            )
        } else {
            format!(
                "Existing copies were modified: {}.",
                changed_existing.join("; ")
            )
        };
        record(
            "alreadyMigrated.untouched",
            ValidationSeverity::Error,
            changed_existing.is_empty(),
            existing_detail,
        );

        if expectations.target_agent == AgentKind::OpenCode {
            if let Some(visible) = &expectations.open_code_visible_ids {
                let not_visible: Vec<&String> = target_id_by_origin
                    .iter()
                    .filter(|(origin, target_id)| {
                        planned_origin_ids.contains(*origin) && !visible.contains(*target_id)
                    })
                    .map(|(_, target_id)| target_id)
                    .collect();
                let detail = if not_visible.is_empty() {
                    "OpenCode's API lists every migrated session.".to_string()
                } else {
                    format!(
                        "OpenCode's API does not list {} migrated session(s). Reload OpenCode to see them.",
                        not_visible.len()
                    )
                };
                record(
                    "openCode.visible",
                    ValidationSeverity::Warning,
                    not_visible.is_empty(),
                    detail,
                );
            } else {
                record(
                    "openCode.visible",
                    ValidationSeverity::Info,
                    true,
                    "OpenCode was not running, so API visibility was not checked. Database checks passed independently."
                        .to_string(),
                );
            }
        }

        let mappings: Vec<SessionMapping> = expectations
            .planned
            .iter()
            .map(|session| {
                let target_id = target_id_by_origin.get(&session.origin_id).cloned();
                let verified = session_ok.get(&session.id).copied().unwrap_or(false);
                SessionMapping {
                    id: Uuid::new_v4().to_string(),
                    job_id: job_id.to_string(),
                    source_agent: expectations.source_agent,
                    source_session_id: session.id.clone(),
                    target_agent: expectations.target_agent,
                    target_session_id: target_id,
                    status: if verified {
                        MappingStatus::Verified
                    } else {
                        MappingStatus::Failed
                    },
                    verified_at: if verified { Some(now) } else { None },
                }
            })
            .collect();

        Ok(ValidationOutcome { results, mappings })
    }

    /// The origin id is the key that links a destination row back to its source session.
    pub fn origin_id_from_composite_id(id: &str) -> String {
        if let Some(slash) = id.rfind('/') {
            return id[slash + 1..].to_string();
        }
        match id.find(':') {
            Some(separator) => id[separator + 1..].to_string(),
            None => id.to_string(),
        }
    }
}
