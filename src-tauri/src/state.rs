use chrono::{DateTime, Utc};
use serde::Serialize;
use berth_core::agents::{AgentRegistry, CoreResult};
use berth_core::app::{self as core_app, RefreshReport};
use berth_core::db::AppDatabase;
use berth_core::environment::{AppPaths, HostEnvironment};
use berth_core::migration::{MigrationCatalog, MigrationEngine};
use berth_core::models::*;
use berth_core::remote::{IndexHealth, IndexPaths, IndexRuntime, IndexStatus, SessionIngest};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupState {
    pub startup: String,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub startup: String,
    pub message: Option<String>,
    pub preferences: AppPreferences,
    pub index_health: IndexHealth,
    pub installations: Vec<AgentInstallation>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressPayload {
    pub agent: String,
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationStatusPayload {
    pub status: String,
}

#[derive(Clone)]
pub struct AppState {
    pub environment: HostEnvironment,
    pub paths: AppPaths,
    pub db: AppDatabase,
    pub registry: Arc<AgentRegistry>,
    pub catalog: MigrationCatalog,
    pub runtime: Arc<Mutex<IndexRuntime>>,
    pub ingest: Arc<SessionIngest>,
    pub startup: Arc<Mutex<StartupState>>,
    pub index_health: Arc<Mutex<IndexHealth>>,
    pub last_refresh: Arc<Mutex<Option<DateTime<Utc>>>>,
    pub refresh_lock: Arc<Mutex<()>>,
}

impl AppState {
    pub fn new() -> CoreResult<Self> {
        let environment = HostEnvironment::current();
        let paths = AppPaths::standard(&environment);
        let db = AppDatabase::open_for_paths(&paths)?;
        let registry = Arc::new(AgentRegistry::standard(&environment));
        let catalog = MigrationCatalog::standard(&environment);
        let runtime = Arc::new(Mutex::new(IndexRuntime::new(environment.clone())));
        let ingest = Arc::new(SessionIngest::with_live_http(
            environment.clone(),
            IndexPaths::standard(&environment),
            registry.clone(),
        ));
        let initial_health = runtime
            .lock()
            .map(|rt| rt.health())
            .unwrap_or_else(|_| IndexHealth::default());
        Ok(Self {
            environment,
            paths,
            db,
            registry,
            catalog,
            runtime,
            ingest,
            startup: Arc::new(Mutex::new(StartupState { startup: "loading".into(), message: None })),
            index_health: Arc::new(Mutex::new(initial_health)),
            last_refresh: Arc::new(Mutex::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        })
    }

    pub fn set_startup(&self, state: &str, message: Option<String>) {
        if let Ok(mut guard) = self.startup.lock() {
            *guard = StartupState { startup: state.to_string(), message };
        }
    }

    pub fn startup_state(&self) -> StartupState {
        self.startup
            .lock()
            .map(|g| g.clone())
            .unwrap_or(StartupState { startup: "failed".into(), message: Some("State unavailable".into()) })
    }

    pub fn health(&self) -> IndexHealth {
        self.index_health
            .lock()
            .map(|h| h.clone())
            .unwrap_or_else(|_| IndexHealth::default())
    }

    pub fn set_health(&self, health: IndexHealth) {
        if let Ok(mut guard) = self.index_health.lock() {
            *guard = health;
        }
    }

    pub fn preferences(&self) -> AppPreferences {
        self.db.load_preferences().unwrap_or_default()
    }

    pub fn status_snapshot(&self) -> AppStatus {
        let startup = self.startup_state();
        AppStatus {
            startup: startup.startup,
            message: startup.message,
            preferences: self.preferences(),
            index_health: self.health(),
            installations: self.db.installations().unwrap_or_default(),
        }
    }

    /// Performs the startup Context Index preparation and initial ingest (never index refresh).
    pub fn bootstrap(&self) -> AppStatus {
        self.set_startup("loading", None);
        let ensure_result = {
            match self.runtime.lock() {
                Ok(mut rt) => rt.ensure_ready(),
                Err(_) => Err(berth_core::agents::CoreError::msg("Local index state is unavailable")),
            }
        };
        let health = self
            .runtime
            .lock()
            .map(|rt| rt.health())
            .unwrap_or_else(|_| IndexHealth::default());
        self.set_health(health.clone());
        match ensure_result {
            Ok(healthy) if healthy.status == IndexStatus::Healthy => {
                let ingest_warning = match self.ingest.ingest_new_sessions() {
                    Ok(_) => None,
                    Err(error) => Some(format!(
                        "The Context Index is running, but sessions could not be published: {error}"
                    )),
                };
                self.set_startup("ready", ingest_warning);
            }
            Ok(_) => {
                self.set_startup("blocked", Some(health.detail.clone()));
            }
            Err(error) => {
                let detail = health.detail.clone();
                self.set_startup(
                    "blocked",
                    Some(if detail.is_empty() { error.to_string() } else { detail }),
                );
            }
        }
        self.status_snapshot()
    }

    pub fn migration_engine(&self) -> MigrationEngine {
        MigrationEngine::new(
            self.environment.clone(),
            self.paths.clone(),
            self.db.clone(),
            self.catalog.clone(),
        )
    }

    pub fn backup_root(&self) -> PathBuf {
        core_app::backup_root(&self.preferences(), &self.paths, &self.environment)
    }

    pub fn refresh(&self, progress: core_app::ProgressFn) -> RefreshReport {
        let _guard = self.refresh_lock.lock().ok();
        let report = core_app::refresh_index(&self.environment, &self.db, &self.registry, Some(progress));
        if let Ok(mut guard) = self.last_refresh.lock() {
            *guard = Some(report.finished_at);
        }
        report
    }

    pub fn destination_path(&self, agent: AgentKind) -> Option<String> {
        let installations = self.db.installations().unwrap_or_default();
        // Source root and destination path both fall back the same way as the original view model.
        let installation = installations.iter().find(|i| i.agent == agent)?;
        agent_destination_path(agent, installation)
    }

    pub fn source_root(&self, agent: AgentKind) -> Option<String> {
        let installations = self.db.installations().unwrap_or_default();
        let installation = installations.iter().find(|i| i.agent == agent)?;
        installation
            .root_path
            .clone()
            .or_else(|| installation.store_path.clone())
    }

    pub fn copies_at_destination(&self, source_agent: AgentKind, target_agent: AgentKind, destination: &Path) -> Vec<String> {
        let _ = source_agent;
        let Some(access) = self.catalog.destination(target_agent) else { return vec![] };
        match access.origin_map(destination) {
            Ok(records) => records.into_iter().map(|r| r.origin_id).collect(),
            Err(_) => vec![],
        }
    }

    pub fn copied_to_opencode(&self, session: &SessionSummary) -> bool {
        if session.agent != AgentKind::ClaudeCode {
            return false;
        }
        let installations = self.db.installations().unwrap_or_default();
        let Some(installation) = installations.iter().find(|i| i.agent == AgentKind::OpenCode) else {
            return false;
        };
        let Some(path) = installation.store_path.clone() else { return false };
        let Some(access) = self.catalog.destination(AgentKind::OpenCode) else { return false };
        access
            .origin_map(Path::new(&path))
            .map(|records| records.iter().any(|r| r.origin_id == session.original_id))
            .unwrap_or(false)
    }

    pub fn context_files(&self) -> Vec<ContextFile> {
        let installations = self.db.installations().unwrap_or_default();
        let claude_root = installations
            .iter()
            .find(|i| i.agent == AgentKind::ClaudeCode)
            .and_then(|i| i.root_path.clone());
        let projects = self.db.projects(None).unwrap_or_default();
        let paths: Vec<String> = projects.into_iter().map(|p| p.path).collect();
        let claude_path = claude_root.as_ref().map(PathBuf::from);
        berth_core::context::discover(&self.environment, claude_path.as_deref(), &paths)
    }
}

pub fn agent_destination_path(agent: AgentKind, installation: &AgentInstallation) -> Option<String> {
    if agent == AgentKind::ClaudeCode {
        installation.root_path.clone()
    } else {
        installation.store_path.clone().or_else(|| installation.root_path.clone())
    }
}

