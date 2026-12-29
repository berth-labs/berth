use crate::state::{
    agent_destination_path, AppState, AppStatus, MigrationStatusPayload, ProgressPayload,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use berth_core::agents::{AgentAdapter, CoreError};
use berth_core::app::RefreshReport;
use berth_core::context;
use berth_core::db::{IndexCounts, SessionQuery, SessionSort};
use berth_core::harness::{self, HarnessApp};
use berth_core::migration::process_detector::DestinationProcessDetector;
use berth_core::models::*;
use berth_core::remote::{IndexHealth, IndexStatus};
use berth_core::util;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

fn err_string(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn spawn_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(err_string)?
}

// MARK: - App / preferences / index

#[tauri::command]
pub fn app_status(state: State<'_, AppState>) -> AppStatus {
    state.status_snapshot()
}

#[tauri::command]
pub async fn bootstrap_app(state: State<'_, AppState>) -> Result<AppStatus, String> {
    let state = state.inner().clone();
    spawn_blocking(move || Ok(state.bootstrap())).await
}

#[tauri::command]
pub fn get_preferences(state: State<'_, AppState>) -> AppPreferences {
    state.preferences()
}

#[tauri::command]
pub fn save_preferences(state: State<'_, AppState>, preferences: AppPreferences) -> Result<AppPreferences, String> {
    state.db.save_preferences(&preferences).map_err(err_string)?;
    Ok(state.preferences())
}

#[tauri::command]
pub fn list_installations(state: State<'_, AppState>) -> Result<Vec<AgentInstallation>, String> {
    state.db.installations().map_err(err_string)
}

#[tauri::command]
pub async fn refresh_index(app: AppHandle, state: State<'_, AppState>) -> Result<RefreshReport, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let app_handle = app.clone();
        let progress: berth_core::app::ProgressFn = Arc::new(move |agent, progress| {
            let _ = app_handle.emit(
                "index://progress",
                ProgressPayload { agent: agent.raw().to_string(), completed: progress.completed, total: progress.total },
            );
        });
        Ok(state.refresh(progress))
    }).await
}

#[tauri::command]
pub fn get_index_health(state: State<'_, AppState>) -> IndexHealth {
    state.health()
}

#[tauri::command]
pub async fn start_context_index(state: State<'_, AppState>) -> Result<IndexHealth, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let health = {
            let mut runtime = state.runtime.lock().map_err(|_| "Local index state is unavailable".to_string())?;
            runtime.ensure_ready().map_err(err_string)?
        };
        state.set_health(health.clone());
        Ok(health)
    }).await
}

#[tauri::command]
pub async fn stop_context_index(state: State<'_, AppState>) -> Result<IndexHealth, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let health = {
            let mut runtime = state.runtime.lock().map_err(|_| "Local index state is unavailable".to_string())?;
            runtime.stop().map_err(err_string)?
        };
        state.set_health(health.clone());
        Ok(health)
    }).await
}

#[tauri::command]
pub async fn restart_context_index(state: State<'_, AppState>) -> Result<IndexHealth, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let health = {
            let mut runtime = state.runtime.lock().map_err(|_| "Local index state is unavailable".to_string())?;
            runtime.restart().map_err(err_string)?
        };
        state.set_health(health.clone());
        Ok(health)
    }).await
}

#[tauri::command]
pub async fn reindex_context_index(state: State<'_, AppState>) -> Result<(), String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        state.ingest.ingest_new_sessions().map_err(err_string)?;
        let mut health = state.health();
        health.last_ingest_at = Some(Utc::now());
        state.set_health(health);
        Ok(())
    }).await
}

// MARK: - Projects / sessions / reader

#[tauri::command]
pub async fn projects_list(state: State<'_, AppState>) -> Result<Vec<ProjectSummary>, String> {
    let state = state.inner().clone();
    spawn_blocking(move || state.db.projects(None).map_err(err_string)).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionQueryInput {
    pub agent: Option<AgentKind>,
    pub project_id: Option<String>,
    #[serde(default)]
    pub text: String,
    pub include_subagents: Option<bool>,
    pub sort: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListResponse {
    pub sessions: Vec<SessionSummary>,
    pub total_matches: usize,
}

#[tauri::command]
pub async fn sessions_query(state: State<'_, AppState>, query: SessionQueryInput) -> Result<SessionListResponse, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let sort = match query.sort.as_deref() {
            Some("title") => SessionSort::Title,
            Some("messages") => SessionSort::Messages,
            _ => SessionSort::RecentActivity,
        };
        let db_query = SessionQuery {
            agent: query.agent,
            project_id: query.project_id,
            text: query.text,
            include_subagents: query.include_subagents.unwrap_or(true),
            sort,
            limit: 1_000_000,
        };
        let mut all = state.db.query_sessions(&db_query).map_err(err_string)?;
        let total_matches = all.len();
        let limit = query.limit.unwrap_or(5_000);
        if all.len() > limit {
            all.truncate(limit);
        }
        Ok(SessionListResponse { sessions: all, total_matches })
    }).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBundle {
    pub session: SessionSummary,
    pub parent: Option<SessionSummary>,
    pub children: Vec<SessionSummary>,
    pub copied_to_opencode: bool,
}

#[tauri::command]
pub async fn session_bundle(state: State<'_, AppState>, id: String) -> Result<SessionBundle, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let session = state
            .db
            .session(&id)
            .map_err(err_string)?
            .ok_or_else(|| "This session is no longer in the index. Refresh to update it.".to_string())?;
        let parent = match &session.parent_session_id {
            Some(parent_id) => state.db.session(parent_id).map_err(err_string)?,
            None => None,
        };
        let children = state.db.children_of(&session.id).map_err(err_string)?;
        let copied = state.copied_to_opencode(&session);
        Ok(SessionBundle { session, parent, children, copied_to_opencode: copied })
    }).await
}

#[tauri::command]
pub async fn read_session_page(
    state: State<'_, AppState>,
    session_id: String,
    offset: usize,
    limit: usize,
) -> Result<MessagePage, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let session = state
            .db
            .session(&session_id)
            .map_err(err_string)?
            .ok_or_else(|| "This session is no longer in the index. Refresh to update it.".to_string())?;
        let adapter = state
            .registry
            .adapter(session.agent)
            .ok_or_else(|| format!("No reader is available for {}.", session.agent.display_name()))?;
        adapter.page(&session, offset, limit).map_err(err_string)
    }).await
}

#[tauri::command]
pub fn resume_session(agent: AgentKind, original_id: String, project_path: String) -> Result<(), String> {
    let quoted_id = util::shell_quote(&original_id);
    let command = match agent {
        AgentKind::ClaudeCode => format!("claude --resume {quoted_id}"),
        AgentKind::OpenCode => format!("opencode --session {quoted_id}"),
        AgentKind::Codex => format!("codex resume {quoted_id}"),
        AgentKind::Antigravity => format!("antigravity --resume {quoted_id}"),
        AgentKind::Zcode => return Err("ZCode sessions do not have a resume command.".to_string()),
    };
    let script = format!("cd {} && {}", util::shell_quote(&project_path), command);
    let output = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "tell application \"Terminal\" to do script (item 1 of argv)",
            "-e",
            "end run",
            "--",
            &script,
        ])
        .output()
        .map_err(err_string)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "Could not open Terminal.".into() } else { stderr });
    }
    Ok(())
}

#[tauri::command]
pub fn reveal_path(path: String) -> Result<(), String> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-R", &path])
        .status()
        .map_err(err_string)?;
    if status.success() {
        Ok(())
    } else {
        Err("Could not reveal the path in Finder.".to_string())
    }
}

#[tauri::command]
pub fn pick_path(directories: bool) -> Option<String> {
    let dialog = rfd::FileDialog::new();
    let picked = if directories { dialog.pick_folder() } else { dialog.pick_file() };
    picked.map(|p| p.to_string_lossy().to_string())
}

// MARK: - Context files

#[tauri::command]
pub async fn context_files_list(state: State<'_, AppState>) -> Result<Vec<ContextFile>, String> {
    let state = state.inner().clone();
    spawn_blocking(move || Ok(state.context_files())).await
}

fn lookup_context_file(state: &AppState, path: &str, kind: ContextKind) -> ContextFile {
    if let Some(found) = state.context_files().into_iter().find(|f| f.path == path) {
        return found;
    }
    let path_buf = PathBuf::from(path);
    let metadata = std::fs::metadata(&path_buf).ok();
    let modified_at = metadata
        .as_ref()
        .and_then(|m| m.modified().ok())
        .map(DateTime::<Utc>::from);
    ContextFile {
        path: path.to_string(),
        display_name: path_buf
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        agent: None,
        kind,
        project_path: None,
        size_bytes: metadata.as_ref().map(|m| m.len() as i64).unwrap_or(0),
        modified_at,
    }
}

#[tauri::command]
pub async fn context_preview(state: State<'_, AppState>, path: String, kind: ContextKind) -> Result<ContextPreview, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let file = lookup_context_file(&state, &path, kind);
        context::preview(&file, 200_000).map_err(err_string)
    }).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyInstructionResult {
    pub source: String,
    pub destination: String,
    pub previous_version_backup: Option<String>,
}

#[tauri::command]
pub async fn context_copy(
    state: State<'_, AppState>,
    source_path: String,
    project_path: String,
    file_name: String,
    overwrite: bool,
) -> Result<CopyInstructionResult, String> {
    if file_name != "AGENTS.md" && file_name != "CLAUDE.md" {
        return Err("Only AGENTS.md and CLAUDE.md can be copied.".to_string());
    }
    let state = state.inner().clone();
    spawn_blocking(move || {
        let source = lookup_context_file(&state, &source_path, ContextKind::Instructions);
        let destination = Path::new(&project_path).join(&file_name);
        let result = context::copy_instruction(&source, &destination, overwrite, None).map_err(err_string)?;
        Ok(CopyInstructionResult {
            source: result.source,
            destination: result.destination,
            previous_version_backup: result.previous_version_backup,
        })
    }).await
}

// MARK: - Migration

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationOverview {
    pub source_agent: AgentKind,
    pub target_agent: AgentKind,
    pub source_root: Option<String>,
    pub destination_path: Option<String>,
    pub destination_status: InstallationStatus,
    pub writer_status: Option<WriterStatus>,
    pub destination_running: Vec<String>,
    pub copies_at_destination: Vec<String>,
    pub jobs: Vec<MigrationJob>,
    pub backups: Vec<BackupRecord>,
    pub backup_root: String,
}

#[tauri::command]
pub async fn migration_overview(
    state: State<'_, AppState>,
    source_agent: AgentKind,
    target_agent: AgentKind,
) -> Result<MigrationOverview, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let installations = state.db.installations().map_err(err_string)?;
        let source_inst = installations.iter().find(|i| i.agent == source_agent);
        let source_root = source_inst.and_then(|i| i.root_path.clone().or_else(|| i.store_path.clone()));
        let dest_inst = installations.iter().find(|i| i.agent == target_agent);
        let destination_path = dest_inst.and_then(|i| agent_destination_path(target_agent, i));
        let destination_status = dest_inst.map(|i| i.status.clone()).unwrap_or(InstallationStatus::NotFound);
        let engine = state.migration_engine();
        let writer_status = destination_path
            .as_ref()
            .and_then(|p| engine.writer_status(Path::new(p), target_agent).ok());
        let destination_running = DestinationProcessDetector::running_processes(target_agent);
        let copies_at_destination = destination_path
            .as_ref()
            .map(|p| state.copies_at_destination(source_agent, target_agent, Path::new(p)))
            .unwrap_or_default();
        let jobs = engine.jobs(100).unwrap_or_default();
        let backups = engine.backups(100).unwrap_or_default();
        let backup_root = state.backup_root().to_string_lossy().to_string();
        Ok(MigrationOverview {
            source_agent,
            target_agent,
            source_root,
            destination_path,
            destination_status,
            writer_status,
            destination_running,
            copies_at_destination,
            jobs,
            backups,
            backup_root,
        })
    }).await
}

#[tauri::command]
pub async fn migration_plan(state: State<'_, AppState>, selection: MigrationSelection) -> Result<MigrationPlan, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let source_root = state.source_root(selection.source_agent).unwrap_or_default();
        let destination = state
            .destination_path(selection.target_agent)
            .ok_or_else(|| format!("The {} store was not found.", selection.target_agent.display_name()))?;
        let engine = state.migration_engine();
        engine.plan(&selection, &source_root, Path::new(&destination)).map_err(err_string)
    }).await
}

fn message_pages(adapter: &dyn AgentAdapter, session: &SessionSummary, limit: usize) -> Result<Vec<Message>, CoreError> {
    let mut offset = 0usize;
    let mut messages = Vec::new();
    loop {
        let page = adapter.page(session, offset, limit)?;
        messages.extend(page.messages);
        match page.next_offset {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    Ok(messages)
}

fn publish_migrated(state: &AppState, report: &MigrationReport) -> Option<String> {
    let mut failures: Vec<String> = Vec::new();
    for mapping in &report.mappings {
        if mapping.status != MappingStatus::Verified {
            continue;
        }
        let Some(target_id) = &mapping.target_session_id else { continue };
        let composite = SessionSummary::composite_id(mapping.target_agent, target_id);
        let session = match state.db.session(&composite) {
            Ok(Some(session)) => session,
            _ => continue,
        };
        let Some(adapter) = state.registry.adapter(session.agent) else { continue };
        let messages = match message_pages(adapter, &session, 40) {
            Ok(messages) => messages,
            Err(error) => {
                failures.push(format!("{}: {error}", session.title));
                continue;
            }
        };
        if let Err(error) = state.ingest.publish(&session, &messages) {
            failures.push(format!("{}: {error}", session.title));
        }
    }
    if failures.is_empty() {
        None
    } else {
        Some(format!("Some migrated sessions could not be published to the Context Index: {}", failures.join("; ")))
    }
}

#[tauri::command]
pub async fn migration_execute(app: AppHandle, state: State<'_, AppState>, plan: MigrationPlan) -> Result<MigrationReport, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let destination = PathBuf::from(&plan.destination_database);
        let backup_root = state.backup_root();
        let engine = state.migration_engine();
        let app_handle = app.clone();
        let progress = move |status: MigrationJobStatus| {
            let wire = serde_json::to_value(status)
                .ok()
                .and_then(|v| v.as_str().map(|s| s.to_string()))
                .unwrap_or_else(|| "migrating".to_string());
            let _ = app_handle.emit("migration://status", MigrationStatusPayload { status: wire });
        };
        let mut report = engine
            .execute(&plan, &destination, &backup_root, Some(&progress))
            .map_err(err_string)?;
        report.publish_warning = publish_migrated(&state, &report);
        // Refresh the index after the write so migrated sessions appear in lists immediately.
        let app_handle = app.clone();
        let refresh_progress: berth_core::app::ProgressFn = Arc::new(move |agent, progress| {
            let _ = app_handle.emit(
                "index://progress",
                ProgressPayload { agent: agent.raw().to_string(), completed: progress.completed, total: progress.total },
            );
        });
        let _ = state.refresh(refresh_progress);
        Ok(report)
    }).await
}

#[tauri::command]
pub async fn migration_verify_existing(
    state: State<'_, AppState>,
    selection: MigrationSelection,
) -> Result<Vec<MigrationValidationResult>, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let destination = state
            .destination_path(selection.target_agent)
            .ok_or_else(|| format!("The {} store was not found.", selection.target_agent.display_name()))?;
        let engine = state.migration_engine();
        engine.verify_existing(&selection, Path::new(&destination)).map_err(err_string)
    }).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationJobDetails {
    pub validations: Vec<MigrationValidationResult>,
    pub mappings: Vec<SessionMapping>,
}

#[tauri::command]
pub async fn migration_job_details(state: State<'_, AppState>, job_id: String) -> Result<MigrationJobDetails, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let engine = state.migration_engine();
        Ok(MigrationJobDetails {
            validations: engine.validations(&job_id).map_err(err_string)?,
            mappings: engine.mappings(&job_id).map_err(err_string)?,
        })
    }).await
}

#[tauri::command]
pub async fn migration_restore(
    state: State<'_, AppState>,
    backup_id: String,
    target_agent: AgentKind,
) -> Result<MigrationJob, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        let destination = state
            .destination_path(target_agent)
            .ok_or_else(|| format!("The {} store was not found.", target_agent.display_name()))?;
        let backup_root = state.backup_root();
        let engine = state.migration_engine();
        engine
            .restore(&backup_id, Path::new(&destination), &backup_root, target_agent)
            .map_err(err_string)
    }).await
}

// MARK: - Harness (MCP + Skills)

#[tauri::command]
pub async fn mcp_catalog(state: State<'_, AppState>) -> Result<harness::McpCatalogView, String> {
    let state = state.inner().clone();
    spawn_blocking(move || harness::mcp_catalog(&state.db, &state.environment).map_err(err_string)).await
}

#[tauri::command]
pub async fn mcp_set_enabled(
    state: State<'_, AppState>,
    server_id: String,
    harness: HarnessApp,
    enabled: bool,
) -> Result<harness::McpCatalogView, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        harness::mcp_set_enabled(&state.db, &state.environment, &server_id, harness, enabled).map_err(err_string)
    }).await
}

#[tauri::command]
pub async fn mcp_import(state: State<'_, AppState>, names: Option<Vec<String>>) -> Result<harness::McpImportResult, String> {
    let state = state.inner().clone();
    spawn_blocking(move || harness::mcp_import(&state.db, &state.environment, names).map_err(err_string)).await
}

#[tauri::command]
pub async fn skills_catalog(state: State<'_, AppState>) -> Result<harness::SkillCatalogView, String> {
    let state = state.inner().clone();
    spawn_blocking(move || harness::skills_catalog(&state.db, &state.environment).map_err(err_string)).await
}

#[tauri::command]
pub async fn skill_set_enabled(
    state: State<'_, AppState>,
    skill_id: String,
    harness: HarnessApp,
    enabled: bool,
) -> Result<harness::SkillCatalogView, String> {
    let state = state.inner().clone();
    spawn_blocking(move || {
        harness::skill_set_enabled(&state.db, &state.environment, &skill_id, harness, enabled).map_err(err_string)
    }).await
}

#[tauri::command]
pub async fn skills_migrate_preview(
    state: State<'_, AppState>,
    names: Option<Vec<String>>,
) -> Result<harness::SkillMigrationPreview, String> {
    let state = state.inner().clone();
    spawn_blocking(move || harness::skills_migrate_preview(&state.db, &state.environment, names).map_err(err_string)).await
}

#[tauri::command]
pub async fn skills_migrate(state: State<'_, AppState>, names: Option<Vec<String>>) -> Result<harness::SkillMigrationResult, String> {
    let state = state.inner().clone();
    spawn_blocking(move || harness::skills_migrate(&state.db, &state.environment, names).map_err(err_string)).await
}

// MARK: - App info

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub index_database_path: String,
    pub backup_directory: String,
    pub default_backup_directory: String,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    let preferences = state.preferences();
    let default_backups = state.paths.default_backups();
    let current = berth_core::app::backup_root(&preferences, &state.paths, &state.environment);
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        index_database_path: state.paths.index_database().to_string_lossy().to_string(),
        backup_directory: current.to_string_lossy().to_string(),
        default_backup_directory: default_backups.to_string_lossy().to_string(),
    }
}

// Silence unused imports that are re-exported for tests/other modules.
#[allow(dead_code)]
fn _unused_types(_: IndexCounts, _: BTreeMap<String, usize>, _: IndexStatus) {}
