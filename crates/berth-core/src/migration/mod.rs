use crate::agents::{CoreResult, CoreError};
use crate::models::*;
use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct WriterInput {
    pub session: SessionSummary,
    pub messages: Vec<Message>,
    pub parent_target_id: Option<String>,
}

#[derive(Debug)]
pub struct PreparedWrite {
    pub counts: LegacyCounts,
    pub skipped: BTreeMap<String, usize>,
    pub target_id_by_origin: BTreeMap<String, String>,
    pub payload: Box<dyn Any + Send + Sync>,
}

#[derive(Debug, Clone, Default)]
pub struct WriteReceipt {
    pub created_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OriginRecord {
    pub target_session_id: String,
    pub origin_agent: Option<AgentKind>,
    pub origin_id: String,
    pub origin_parent_id: Option<String>,
    pub parent_target_session_id: Option<String>,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DestinationCounts {
    pub messages: usize,
    pub user_prompts: usize,
    pub tool_calls: usize,
}

#[derive(Debug, Clone)]
pub enum BackupKind {
    Sqlite(PathBuf),
    Files { root: PathBuf, index_files: Vec<PathBuf> },
}

pub trait DestinationAccess: Send + Sync {
    fn kind(&self) -> AgentKind;
    fn writer_status(&self, destination: &Path) -> CoreResult<WriterStatus>;
    fn origin_map(&self, destination: &Path) -> CoreResult<Vec<OriginRecord>>;
    fn state_signature(&self, destination: &Path) -> CoreResult<String>;
    fn session_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>>;
    fn counts(&self, session_id: &str, destination: &Path) -> CoreResult<DestinationCounts>;
    fn integrity_check(&self, destination: &Path) -> CoreResult<String>;
    fn existing_project_ids(&self, destination: &Path) -> CoreResult<BTreeSet<String>>;
    fn backup_kind(&self, destination: &Path) -> BackupKind;
    fn target_session_id(&self, source: AgentKind, origin_id: &str) -> String;
}

pub trait DestinationWriter: Send + Sync {
    fn kind(&self) -> AgentKind;
    fn writer_version(&self) -> String;
    fn prepare(
        &self,
        inputs: &[WriterInput],
        destination: &Path,
        existing_project_ids: &BTreeSet<String>,
    ) -> CoreResult<PreparedWrite>;
    fn apply(&self, prepared: &PreparedWrite, destination: &Path) -> CoreResult<WriteReceipt>;
}

#[derive(Clone)]
pub struct MigrationCatalog {
    pub adapters: Arc<crate::agents::AgentRegistry>,
    pub writers: BTreeMap<AgentKind, Arc<dyn DestinationWriter>>,
    pub destinations: BTreeMap<AgentKind, Arc<dyn DestinationAccess>>,
}

impl MigrationCatalog {
    pub fn standard(environment: &crate::environment::HostEnvironment) -> Self {
        use crate::agents::*;
        let adapters = Arc::new(AgentRegistry::standard(environment));
        let mut writers: BTreeMap<AgentKind, Arc<dyn DestinationWriter>> = BTreeMap::new();
        let mut destinations: BTreeMap<AgentKind, Arc<dyn DestinationAccess>> = BTreeMap::new();
        writers.insert(AgentKind::OpenCode, Arc::new(opencode::OpenCodeWriter::new()));
        destinations.insert(AgentKind::OpenCode, Arc::new(opencode::OpenCodeDestination::new()));
        writers.insert(AgentKind::ClaudeCode, Arc::new(claude::ClaudeCodeWriter::new()));
        destinations.insert(AgentKind::ClaudeCode, Arc::new(claude::ClaudeCodeDestination::new()));
        writers.insert(AgentKind::Codex, Arc::new(codex::CodexWriter::new()));
        destinations.insert(AgentKind::Codex, Arc::new(codex::CodexDestination::new()));
        writers.insert(AgentKind::Zcode, Arc::new(zcode::ZCodeWriter::new()));
        destinations.insert(AgentKind::Zcode, Arc::new(zcode::ZCodeDestination::new()));
        writers.insert(AgentKind::Antigravity, Arc::new(antigravity::AntigravityWriter::new()));
        destinations.insert(AgentKind::Antigravity, Arc::new(antigravity::AntigravityDestination::new()));
        Self { adapters, writers, destinations }
    }

    pub fn writer(&self, kind: AgentKind) -> Option<Arc<dyn DestinationWriter>> {
        self.writers.get(&kind).cloned()
    }

    pub fn destination(&self, kind: AgentKind) -> Option<Arc<dyn DestinationAccess>> {
        self.destinations.get(&kind).cloned()
    }
}

pub fn unsupported() -> CoreError {
    CoreError::msg("operation not supported for this destination")
}

pub mod backup;
pub mod deterministic_id;
pub mod engine;
pub(crate) mod errors;
pub mod loader;
pub mod normalizer;
pub mod origin_marker;
pub mod process_detector;
pub mod repository;
pub mod validator;
pub mod visibility;

pub use backup::{BackupManager, BackupManifest, BackupVerification};
pub use deterministic_id::DeterministicID;
pub use engine::MigrationEngine;
pub use loader::{LoadedMessages, MessageLoader};
pub use normalizer::{
    ConversationNormalizer, NormalizedConversation, NormalizedTool, NormalizedTurn,
};
pub use origin_marker::{OriginMarker, ParsedOrigin};
pub use process_detector::{
    CommandOutput, DestinationProcessDetector, OpenCodeProcessDetector,
};
pub use repository::MigrationRepository;
pub use validator::{
    Expectations, MigrationValidator, ValidationExpectations, ValidationOutcome,
};
pub use visibility::OpenCodeVisibility;

/// Derives the destination store path for a migration target from its discovered installation.
pub fn destination_path(installation: Option<&AgentInstallation>) -> Option<String> {
    let installation = installation?;
    match installation.agent {
        AgentKind::ClaudeCode => installation
            .root_path
            .clone()
            .or_else(|| installation.store_path.clone()),
        _ => installation
            .store_path
            .clone()
            .or_else(|| installation.root_path.clone()),
    }
}
