use crate::models::*;
use crate::environment::HostEnvironment;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Message(String),
    #[error("not found: {0}")]
    NotFound(String),
}

impl CoreError {
    pub fn msg(message: impl Into<String>) -> Self {
        CoreError::Message(message.into())
    }
}

pub type CoreResult<T> = Result<T, CoreError>;

pub type ProgressCallback = dyn Fn(ScanProgress) + Send + Sync;

pub trait AgentAdapter: Send + Sync {
    fn kind(&self) -> AgentKind;
    fn discover(&self, environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation;
    fn scan(
        &self,
        environment: &HostEnvironment,
        installation: &AgentInstallation,
        previous_states: &[SourceScanState],
        progress: Option<&ProgressCallback>,
    ) -> CoreResult<ScanOutcome>;
    fn page(&self, session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage>;
    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>>;
}

pub mod claude;
pub mod opencode;
pub mod codex;
pub mod zcode;
pub mod antigravity;

pub struct AgentRegistry {
    adapters: Vec<Box<dyn AgentAdapter>>,
}

impl AgentRegistry {
    pub fn standard(environment: &HostEnvironment) -> Self {
        Self {
            adapters: vec![
                Box::new(claude::ClaudeCodeAdapter::new(environment.clone())),
                Box::new(opencode::OpenCodeAdapter::new(environment.clone())),
                Box::new(codex::CodexAdapter::new(environment.clone())),
                Box::new(zcode::ZCodeAdapter::new(environment.clone())),
                Box::new(antigravity::AntigravityAdapter::new(environment.clone())),
            ],
        }
    }

    pub fn adapter(&self, kind: AgentKind) -> Option<&dyn AgentAdapter> {
        self.adapters.iter().find(|a| a.kind() == kind).map(|a| a.as_ref())
    }

    pub fn all(&self) -> &[Box<dyn AgentAdapter>] {
        &self.adapters
    }
}
