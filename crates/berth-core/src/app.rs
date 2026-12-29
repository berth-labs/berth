use crate::agents::{AgentAdapter, AgentRegistry, CoreError, CoreResult, ProgressCallback};
use crate::db::AppDatabase;
use crate::environment::{AppPaths, HostEnvironment};
use crate::models::*;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRefreshReport {
    pub agent: AgentKind,
    pub installation: AgentInstallation,
    pub session_count: usize,
    pub files_scanned: usize,
    pub files_reused: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshReport {
    pub agents: Vec<AgentRefreshReport>,
    pub total_sessions: usize,
    pub finished_at: DateTime<Utc>,
}

pub type ProgressFn = Arc<dyn Fn(AgentKind, ScanProgress) + Send + Sync>;

pub fn refresh_index(
    environment: &HostEnvironment,
    db: &AppDatabase,
    registry: &AgentRegistry,
    progress: Option<ProgressFn>,
) -> RefreshReport {
    let overrides = db.load_preferences().map(|p| p.path_overrides).unwrap_or_default();
    let mut results: Vec<AgentRefreshReport> = Vec::new();
    for adapter in registry.all() {
        results.push(refresh_agent(environment, db, adapter.as_ref(), &overrides, progress.clone()));
    }
    let total = results.iter().map(|r| r.session_count).sum();
    RefreshReport { agents: results, total_sessions: total, finished_at: Utc::now() }
}

fn refresh_agent(
    environment: &HostEnvironment,
    db: &AppDatabase,
    adapter: &dyn AgentAdapter,
    overrides: &PathOverrides,
    progress: Option<ProgressFn>,
) -> AgentRefreshReport {
    let kind = adapter.kind();
    let mut installation = adapter.discover(environment, overrides);
    let original = installation.clone();

    if !installation.status.is_available() {
        let result: CoreResult<()> = (|| {
            db.replace_index(kind, &[], &[], Utc::now())?;
            installation.session_count = 0;
            installation.project_count = 0;
            db.save_installations(std::slice::from_ref(&installation))?;
            Ok(())
        })();
        return match result {
            Ok(()) => AgentRefreshReport {
                agent: kind,
                installation,
                session_count: 0,
                files_scanned: 0,
                files_reused: 0,
                error: None,
            },
            Err(error) => failed_report(kind, original, error, db),
        };
    }

    let result: CoreResult<AgentRefreshReport> = (|| {
        let previous = db.source_states(kind)?;
        let outcome = scan_with_progress(adapter, environment, &installation, &previous, kind, progress.clone())?;
        installation.session_count = outcome.sessions.len();
        installation.project_count = outcome.projects.len();
        installation.scanned_at = Some(Utc::now());
        db.replace_index(kind, &outcome.sessions, &outcome.source_states, Utc::now())?;
        db.save_installations(std::slice::from_ref(&installation))?;
        Ok(AgentRefreshReport {
            agent: kind,
            installation: installation.clone(),
            session_count: outcome.sessions.len(),
            files_scanned: outcome.files_scanned,
            files_reused: outcome.files_reused,
            error: None,
        })
    })();
    match result {
        Ok(report) => report,
        Err(error) => failed_report(kind, original, error, db),
    }
}

fn failed_report(kind: AgentKind, mut installation: AgentInstallation, error: CoreError, db: &AppDatabase) -> AgentRefreshReport {
    let message = error.to_string();
    installation.status = InstallationStatus::Unreadable { reason: message.clone() };
    installation.detail = format!("Scan failed: {message}");
    let _ = db.save_installations(std::slice::from_ref(&installation));
    AgentRefreshReport {
        agent: kind,
        installation,
        session_count: 0,
        files_scanned: 0,
        files_reused: 0,
        error: Some(message),
    }
}

fn scan_with_progress(
    adapter: &dyn AgentAdapter,
    environment: &HostEnvironment,
    installation: &AgentInstallation,
    previous: &[SourceScanState],
    kind: AgentKind,
    progress: Option<ProgressFn>,
) -> CoreResult<ScanOutcome> {
    match progress {
        Some(callback) => {
            let forward = move |p: ScanProgress| callback(kind, p);
            let callback_ref: &ProgressCallback = &forward;
            adapter.scan(environment, installation, previous, Some(callback_ref))
        }
        None => adapter.scan(environment, installation, previous, None),
    }
}

pub fn destination_path_for(agent: AgentKind, installations: &[AgentInstallation]) -> Option<String> {
    let installation = installations.iter().find(|i| i.agent == agent)?;
    if agent == AgentKind::ClaudeCode {
        installation.root_path.clone()
    } else {
        installation.store_path.clone().or_else(|| installation.root_path.clone())
    }
}

pub fn backup_root(preferences: &AppPreferences, paths: &AppPaths, environment: &HostEnvironment) -> std::path::PathBuf {
    paths.backups_dir(preferences.backup_directory.as_deref(), environment)
}

pub fn install_default_agents(environment: &HostEnvironment, paths: &AppPaths) -> CoreResult<AppDatabase> {
    let _ = environment;
    AppDatabase::open_for_paths(paths)
}

pub fn standard_services(
    environment: HostEnvironment,
    paths: AppPaths,
    db: AppDatabase,
) -> CoreResult<(Arc<AgentRegistry>, crate::migration::MigrationCatalog)> {
    let registry = Arc::new(AgentRegistry::standard(&environment));
    let catalog = crate::migration::MigrationCatalog::standard(&environment);
    let _ = (paths, db);
    Ok((registry, catalog))
}

#[allow(dead_code)]
pub fn error_message(error: CoreError) -> String {
    error.to_string()
}
