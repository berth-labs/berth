use super::{AgentAdapter, CoreResult, ProgressCallback};
use crate::environment::HostEnvironment;
use crate::migration::{DestinationAccess, DestinationWriter, OriginRecord, PreparedWrite, WriteReceipt};
use crate::models::*;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

mod json_store;
mod mapper;
mod store;
mod util;
mod writer;

pub struct OpenCodeAdapter {
    pub environment: HostEnvironment,
}

impl OpenCodeAdapter {
    pub fn new(environment: HostEnvironment) -> Self {
        Self { environment }
    }
}

fn database_url_for(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join("opencode.db")
    } else {
        path.to_path_buf()
    }
}

fn json_installation(
    data_directory: &Path,
    source: LocationSource,
    detail: String,
) -> AgentInstallation {
    let path = data_directory.to_string_lossy().to_string();
    AgentInstallation {
        agent: AgentKind::OpenCode,
        root_path: Some(path.clone()),
        store_path: Some(path),
        status: InstallationStatus::Available,
        detail,
        version: None,
        schema_summary: Some("JSON sessions".to_string()),
        session_count: 0,
        project_count: 0,
        location_source: source,
        scanned_at: None,
    }
}

fn unreadable_installation(
    data_directory: &Path,
    store_path: &Path,
    reason: String,
    detail: String,
    source: LocationSource,
) -> AgentInstallation {
    AgentInstallation {
        agent: AgentKind::OpenCode,
        root_path: Some(data_directory.to_string_lossy().to_string()),
        store_path: Some(store_path.to_string_lossy().to_string()),
        status: InstallationStatus::Unreadable { reason },
        detail,
        version: None,
        schema_summary: None,
        session_count: 0,
        project_count: 0,
        location_source: source,
        scanned_at: None,
    }
}

impl AgentAdapter for OpenCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn discover(&self, environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation {
        let mut candidates: Vec<(PathBuf, LocationSource)> = Vec::new();
        if let Some(override_path) = overrides
            .open_code_database
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let target = environment.expand_tilde(override_path);
            candidates.push((database_url_for(&target), LocationSource::Override));
        }
        if let Some(data_home) = environment.directory_for_variable("OPENCODE_DATA_HOME") {
            candidates.push((data_home.join("opencode.db"), LocationSource::Environment));
        }
        if let Some(xdg) = environment.directory_for_variable("XDG_DATA_HOME") {
            candidates.push((xdg.join("opencode").join("opencode.db"), LocationSource::Environment));
        }
        candidates.push((
            environment.home_directory.join(".local/share/opencode/opencode.db"),
            LocationSource::DefaultLocation,
        ));

        for (url, source) in &candidates {
            let data_directory = url.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
            let json_present = json_store::storage_root_for_store_path(url).is_some()
                || json_store::storage_root_for_store_path(&data_directory).is_some();
            let database_present = url.exists();

            if database_present {
                if std::fs::File::open(url).is_err() {
                    return unreadable_installation(
                        &data_directory,
                        url,
                        "Permission denied".to_string(),
                        format!("Found {} but it cannot be read.", url.display()),
                        *source,
                    );
                }
                match store::profile(url) {
                    Ok(profile) => {
                        if !profile.has_v2_sessions() && !profile.has_legacy_sessions() {
                            if json_present {
                                return json_installation(
                                    &data_directory,
                                    *source,
                                    "Read-only access to JSON session storage next to an unrecognised database."
                                        .to_string(),
                                );
                            }
                            let tables: Vec<&str> = profile.tables.iter().map(String::as_str).collect();
                            return unreadable_installation(
                                &data_directory,
                                url,
                                "Unrecognised schema".to_string(),
                                format!("The database has no session tables. Found: {}.", tables.join(", ")),
                                *source,
                            );
                        }
                        let mut summary = profile.summary();
                        if json_present {
                            summary.push_str(", JSON sessions");
                        }
                        let file_name = url
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| "opencode.db".to_string());
                        return AgentInstallation {
                            agent: AgentKind::OpenCode,
                            root_path: Some(data_directory.to_string_lossy().to_string()),
                            store_path: Some(url.to_string_lossy().to_string()),
                            status: InstallationStatus::Available,
                            detail: format!("Read-only access to {file_name}"),
                            version: None,
                            schema_summary: Some(summary),
                            session_count: 0,
                            project_count: 0,
                            location_source: *source,
                            scanned_at: None,
                        };
                    }
                    Err(error) => {
                        if json_present {
                            return json_installation(
                                &data_directory,
                                *source,
                                format!(
                                    "Read-only access to JSON session storage. The database could not be opened: {error}"
                                ),
                            );
                        }
                        return unreadable_installation(
                            &data_directory,
                            url,
                            error.to_string(),
                            format!("Could not open {} read-only: {}", url.display(), error),
                            *source,
                        );
                    }
                }
            }

            if json_present {
                return json_installation(
                    &data_directory,
                    *source,
                    "Read-only access to JSON session storage".to_string(),
                );
            }
        }

        let checked: Vec<String> = candidates
            .iter()
            .map(|(url, _)| url.to_string_lossy().to_string())
            .collect();
        let (root_path, location_source) = match candidates.first() {
            Some((url, source)) => (
                Some(
                    url.parent()
                        .map(|parent| parent.to_string_lossy().to_string())
                        .unwrap_or_default(),
                ),
                *source,
            ),
            None => (None, LocationSource::DefaultLocation),
        };
        AgentInstallation {
            agent: AgentKind::OpenCode,
            root_path,
            store_path: None,
            status: InstallationStatus::NotFound,
            detail: format!("No opencode.db found. Checked: {}", checked.join(", ")),
            version: None,
            schema_summary: None,
            session_count: 0,
            project_count: 0,
            location_source,
            scanned_at: None,
        }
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
        let store_url = Path::new(store_path);
        let store_is_directory = std::fs::metadata(store_url).map(|meta| meta.is_dir()).unwrap_or(false);

        let mut sessions: Vec<SessionSummary> = Vec::new();
        let mut issues: Vec<SourceIssue> = Vec::new();
        let mut files_scanned = 0usize;

        if !store_is_directory && store_url.exists() {
            let profile = store::profile(store_url)?;
            let excerpts = store::search_excerpts(store_url, &profile)?;
            sessions = store::sessions(store_url, &profile)?
                .into_iter()
                .map(|mut session| {
                    session.source_path = Some(store_path.to_string());
                    session.search_text = excerpts.get(&session.original_id).cloned().unwrap_or_default();
                    session
                })
                .collect();
            files_scanned += 1;
        }

        let json = json_store::sessions_near(store_url);
        issues.extend(json.issues);
        files_scanned += json.files_scanned;
        let seen: HashSet<String> = sessions.iter().map(|session| session.original_id.clone()).collect();
        if let Some(storage) = json_store::storage_root_for_store_path(store_url) {
            let excerpts = json_store::search_excerpts(&storage);
            for mut json_session in json.sessions {
                if seen.contains(&json_session.original_id) {
                    continue;
                }
                json_session.search_text =
                    excerpts.get(&json_session.original_id).cloned().unwrap_or_default();
                sessions.push(json_session);
            }
        }

        let mut projects_by_id: HashMap<String, ProjectSummary> = HashMap::new();
        for session in &sessions {
            let project = projects_by_id.entry(session.project_id.clone()).or_insert_with(|| ProjectSummary {
                id: session.project_id.clone(),
                agent: AgentKind::OpenCode,
                path: session.project_path.clone(),
                name: util::last_path_component(&session.project_path),
                session_count: 0,
                subagent_count: 0,
                last_activity_at: None,
                path_is_inferred: false,
                agents: Vec::new(),
            });
            if session.is_subagent {
                project.subagent_count += 1;
            } else {
                project.session_count += 1;
            }
            if let Some(activity) = session.updated_at {
                if activity > project.last_activity_at.unwrap_or(chrono::DateTime::<chrono::Utc>::MIN_UTC) {
                    project.last_activity_at = Some(activity);
                }
            }
        }
        let mut projects: Vec<ProjectSummary> = projects_by_id.into_values().collect();
        projects.sort_by(|lhs, rhs| {
            let left = lhs.last_activity_at.unwrap_or(chrono::DateTime::<chrono::Utc>::MIN_UTC);
            let right = rhs.last_activity_at.unwrap_or(chrono::DateTime::<chrono::Utc>::MIN_UTC);
            right.cmp(&left).then_with(|| lhs.id.cmp(&rhs.id))
        });

        if let Some(progress) = progress {
            progress(ScanProgress { completed: 1, total: 1 });
        }
        Ok(ScanOutcome {
            sessions,
            projects,
            source_states: Vec::new(),
            issues,
            files_scanned,
            files_reused: 0,
        })
    }

    fn page(&self, session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
        let store_path = session
            .source_path
            .as_deref()
            .or_else(|| session.metadata.get("databasePath").and_then(Value::as_str));
        let Some(store_path) = store_path else {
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
        if is_json_session(session, store_path) {
            let session_file = session
                .metadata
                .get("sessionFile")
                .and_then(Value::as_str)
                .unwrap_or(store_path);
            return Ok(json_store::messages_near(
                &session.original_id,
                Path::new(session_file),
                offset,
                limit,
            ));
        }
        let database = Path::new(store_path);
        let profile = store::profile(database)?;
        store::messages(database, &session.original_id, &profile, offset, limit)
    }

    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
        let path = session
            .source_path
            .as_deref()
            .or_else(|| session.metadata.get("databasePath").and_then(Value::as_str));
        let Some(path) = path else {
            return Ok(None);
        };
        let path = Path::new(path);
        if !path.is_file() {
            return Ok(None);
        }
        Ok(Some(crate::util::file_fingerprint(path)?))
    }
}

fn is_json_session(session: &SessionSummary, store_path: &str) -> bool {
    if session.metadata.get("storageKind").and_then(Value::as_str) == Some("json") {
        return true;
    }
    if session.metadata.get("storageTable").and_then(Value::as_str) == Some("json") {
        return true;
    }
    if store_path.to_lowercase().ends_with(".json") {
        return true;
    }
    store_path.contains("/storage/session/") || store_path.contains("/storage/message/")
}

pub struct OpenCodeWriter;

impl OpenCodeWriter {
    pub fn new() -> Self {
        Self
    }

    pub const WRITER_VERSION: &'static str = "native-2";
}

impl Default for OpenCodeWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl DestinationWriter for OpenCodeWriter {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn writer_version(&self) -> String {
        Self::WRITER_VERSION.to_string()
    }

    fn prepare(
        &self,
        inputs: &[crate::migration::WriterInput],
        destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite> {
        let profile = store::profile(destination).ok();
        if profile.as_ref().is_some_and(store::OpenCodeSchemaProfile::has_v2_write_schema) {
            Ok(writer::v2_prepare(inputs, existing_project_ids))
        } else {
            Ok(writer::legacy_prepare(inputs, existing_project_ids))
        }
    }

    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt> {
        let profile = store::profile(destination)?;
        if profile.has_v2_write_schema() {
            writer::v2_apply(prepared, destination)
        } else {
            writer::legacy_apply_prepared(prepared, destination)
        }
    }
}

pub struct OpenCodeDestination;

impl OpenCodeDestination {
    pub fn new() -> Self {
        Self
    }
}

impl Default for OpenCodeDestination {
    fn default() -> Self {
        Self::new()
    }
}

impl DestinationAccess for OpenCodeDestination {
    fn kind(&self) -> AgentKind {
        AgentKind::OpenCode
    }

    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus> {
        if !destination.exists() {
            return Ok(WriterStatus {
                is_ready: false,
                detail: format!("No OpenCode database at {}.", destination.display()),
                writer_version: OpenCodeWriter::WRITER_VERSION.to_string(),
            });
        }
        let profile = store::profile(destination)?;
        if profile.has_v2_write_schema() {
            return Ok(WriterStatus {
                is_ready: true,
                detail: format!("v2 tables present ({}).", profile.summary()),
                writer_version: OpenCodeWriter::WRITER_VERSION.to_string(),
            });
        }
        Ok(writer::legacy_writer_status(&profile))
    }

    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>> {
        let profile = store::profile(destination)?;
        store::origin_map(destination, &profile)
    }

    fn state_signature(&self, destination: &Path) -> CoreResult<String> {
        let profile = store::profile(destination)?;
        store::state_signature(destination, &profile)
    }

    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        let profile = store::profile(destination)?;
        store::session_ids(destination, &profile)
    }

    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<crate::migration::DestinationCounts> {
        let profile = store::profile(destination)?;
        store::destination_counts(destination, &profile, session_id)
    }

    fn integrity_check(&self, destination: &Path) -> CoreResult<String> {
        store::quick_check(destination)
    }

    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>> {
        store::project_ids(destination)
    }

    fn backup_kind(&self, destination: &Path) -> crate::migration::BackupKind {
        crate::migration::BackupKind::Sqlite(destination.to_path_buf())
    }

    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String {
        writer::target_session_id(source, origin_id)
    }
}
