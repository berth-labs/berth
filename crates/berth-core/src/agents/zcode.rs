use super::{AgentAdapter, CoreResult, ProgressCallback};
use crate::environment::{HostEnvironment, display_path};
use crate::migration::{BackupKind, DestinationAccess, DestinationCounts, OriginRecord};
use crate::models::*;
use crate::util::file_fingerprint;
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod mapper;
mod normalizer;
mod schema;
mod store;
mod writer;

pub use writer::ZCodeWriter;

use schema as zcode_schema;
use store::ZCodeStore;

pub struct ZCodeAdapter {
    pub environment: HostEnvironment,
}

impl ZCodeAdapter {
    pub fn new(environment: HostEnvironment) -> Self {
        Self { environment }
    }

    fn candidates(
        &self,
        environment: &HostEnvironment,
        overrides: &PathOverrides,
    ) -> Vec<(PathBuf, LocationSource)> {
        let mut candidates: Vec<(PathBuf, LocationSource)> = Vec::new();
        if let Some(override_path) = overrides
            .zcode_database
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let path = environment.expand_tilde(override_path);
            candidates.push((Self::database_url(path), LocationSource::Override));
        }
        if let Some(database_path) = environment.directory_for_variable("ZCODE_DB") {
            candidates.push((
                Self::database_url(database_path),
                LocationSource::Environment,
            ));
        }
        if let Some(home_path) = environment.directory_for_variable("ZCODE_HOME") {
            candidates.push((
                Self::zcode_home_database(home_path),
                LocationSource::Environment,
            ));
        }
        candidates.push((
            environment.home_path(".zcode/cli/db/db.sqlite"),
            LocationSource::DefaultLocation,
        ));
        candidates
    }

    fn database_url(path: PathBuf) -> PathBuf {
        if path.is_dir() {
            path.join("db.sqlite")
        } else {
            path
        }
    }

    fn zcode_home_database(root: PathBuf) -> PathBuf {
        if root.is_file() {
            return root;
        }
        let nested = root.join("cli/db/db.sqlite");
        if nested.exists() {
            return nested;
        }
        let direct = root.join("db.sqlite");
        if direct.exists() {
            return direct;
        }
        let dot_zcode = root.join(".zcode/cli/db/db.sqlite");
        if dot_zcode.exists() {
            return dot_zcode;
        }
        nested
    }
}

impl AgentAdapter for ZCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Zcode
    }

    fn discover(
        &self,
        environment: &HostEnvironment,
        overrides: &PathOverrides,
    ) -> AgentInstallation {
        let candidates = self.candidates(environment, overrides);
        for (path, source) in &candidates {
            if !path.exists() {
                continue;
            }
            let root_path = path.parent().map(display_path);
            let store_path = display_path(path);
            if std::fs::File::open(path).is_err() {
                let mut installation = AgentInstallation::new(AgentKind::Zcode);
                installation.root_path = root_path;
                installation.store_path = Some(store_path.clone());
                installation.status = InstallationStatus::Unreadable {
                    reason: "Permission denied".to_string(),
                };
                installation.detail = format!("Found {store_path} but it cannot be read.");
                installation.location_source = *source;
                return installation;
            }
            match ZCodeStore::new(path).profile() {
                Ok(profile) => {
                    let mut installation = AgentInstallation::new(AgentKind::Zcode);
                    installation.root_path = root_path;
                    installation.store_path = Some(store_path.clone());
                    installation.location_source = *source;
                    if !profile.has_conversation_tables() {
                        installation.status = InstallationStatus::Unreadable {
                            reason: "Unrecognised schema".to_string(),
                        };
                        installation.detail =
                            "The database has no session, message and part tables.".to_string();
                        return installation;
                    }
                    installation.status = InstallationStatus::Available;
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .unwrap_or_else(|| store_path.clone());
                    installation.detail = format!("Read-only access to {name}");
                    installation.schema_summary = Some(profile.summary().to_string());
                    return installation;
                }
                Err(error) => {
                    let mut installation = AgentInstallation::new(AgentKind::Zcode);
                    installation.root_path = root_path;
                    installation.store_path = Some(store_path.clone());
                    installation.status = InstallationStatus::Unreadable {
                        reason: error.to_string(),
                    };
                    installation.detail = format!("Could not open {store_path} read-only: {error}");
                    installation.location_source = *source;
                    return installation;
                }
            }
        }
        let checked = candidates
            .iter()
            .map(|(path, _)| display_path(path))
            .collect::<Vec<_>>()
            .join(", ");
        let mut installation = AgentInstallation::new(AgentKind::Zcode);
        installation.root_path = candidates
            .last()
            .and_then(|(path, _)| path.parent().map(display_path));
        installation.store_path = None;
        installation.status = InstallationStatus::NotFound;
        installation.detail = format!("No ZCode database found. Checked: {checked}");
        installation.location_source = candidates
            .first()
            .map(|(_, source)| *source)
            .unwrap_or(LocationSource::DefaultLocation);
        installation
    }

    fn scan(
        &self,
        _environment: &HostEnvironment,
        installation: &AgentInstallation,
        _previous_states: &[SourceScanState],
        progress: Option<&ProgressCallback>,
    ) -> CoreResult<ScanOutcome> {
        let Some(store_path) = installation.store_path.as_deref() else {
            return Ok(ScanOutcome::default());
        };
        let store = ZCodeStore::new(store_path);
        let profile = store.profile()?;
        let mut sessions = store.sessions(&profile)?;
        for session in &mut sessions {
            session.source_path = Some(store_path.to_string());
        }

        let mut projects_by_id: BTreeMap<String, ProjectSummary> = BTreeMap::new();
        for session in &sessions {
            let project = projects_by_id
                .entry(session.project_id.clone())
                .or_insert_with(|| ProjectSummary {
                    id: session.project_id.clone(),
                    agent: AgentKind::Zcode,
                    path: session.project_path.clone(),
                    name: project_name(&session.project_path),
                    session_count: 0,
                    subagent_count: 0,
                    last_activity_at: None,
                    path_is_inferred: false,
                    agents: vec![AgentKind::Zcode],
                });
            if session.is_subagent {
                project.subagent_count += 1;
            } else {
                project.session_count += 1;
            }
            if let Some(activity) = session.updated_at {
                if project
                    .last_activity_at
                    .map_or(true, |current| activity > current)
                {
                    project.last_activity_at = Some(activity);
                }
            }
        }

        if let Some(callback) = progress {
            callback(ScanProgress {
                completed: 1,
                total: 1,
            });
        }

        let mut projects: Vec<ProjectSummary> = projects_by_id.into_values().collect();
        projects.sort_by(|a, b| {
            let a_date = a.last_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
            let b_date = b.last_activity_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
            b_date.cmp(&a_date).then_with(|| a.id.cmp(&b.id))
        });
        Ok(ScanOutcome {
            sessions,
            projects,
            source_states: Vec::new(),
            issues: Vec::new(),
            files_scanned: 1,
            files_reused: 0,
        })
    }

    fn page(
        &self,
        session: &SessionSummary,
        offset: usize,
        limit: usize,
    ) -> CoreResult<MessagePage> {
        let Some(store_path) = session.source_path.as_deref() else {
            return Ok(MessagePage {
                messages: Vec::new(),
                next_offset: None,
                issues: vec![SourceIssue::new(
                    "no-database",
                    "The session is not linked to a database path.",
                    None,
                    None,
                )],
            });
        };
        ZCodeStore::new(store_path).messages(&session.original_id, offset, limit)
    }

    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
        let Some(store_path) = session.source_path.as_deref() else {
            return Ok(None);
        };
        Ok(Some(file_fingerprint(Path::new(store_path))?))
    }
}

fn project_name(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    match Path::new(path).file_name() {
        Some(name) => name.to_string_lossy().to_string(),
        None => path.to_string(),
    }
}

pub struct ZCodeDestination;

impl ZCodeDestination {
    pub fn new() -> Self {
        Self
    }
}

impl Default for ZCodeDestination {
    fn default() -> Self {
        Self::new()
    }
}

impl DestinationAccess for ZCodeDestination {
    fn kind(&self) -> AgentKind {
        AgentKind::Zcode
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        if !destination.exists() {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!("No ZCode database at {}.", display_path(destination)),
                writer_version: ZCodeWriter::WRITER_VERSION.to_string(),
            });
        }
        ZCodeStore::new(destination).writer_status(ZCodeWriter::WRITER_VERSION)
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        ZCodeStore::new(destination).origin_map()
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        ZCodeStore::new(destination).state_signature()
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        ZCodeStore::new(destination).session_ids()
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts> {
        ZCodeStore::new(destination).counts_for_session(session_id)
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        ZCodeStore::new(destination).quick_check()
    }

    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        ZCodeStore::new(destination).existing_project_ids()
    }

    fn backup_kind(&self, destination: &Path) -> BackupKind {
        BackupKind::Sqlite(destination.to_path_buf())
    }

    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String {
        zcode_schema::session_id(source, origin_id)
    }
}
