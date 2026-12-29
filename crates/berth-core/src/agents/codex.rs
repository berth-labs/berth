use super::{AgentAdapter, CoreResult, ProgressCallback};
use crate::environment::HostEnvironment;
use crate::models::*;

mod destination;
mod paths;
mod records;
mod scanner;
mod shared;
mod store;
mod writer;

pub use destination::CodexDestination;
pub use writer::CodexWriter;

pub(crate) const WRITER_VERSION: &str = "codex-1";

pub struct CodexAdapter {
    pub environment: HostEnvironment,
}

impl CodexAdapter {
    pub fn new(environment: HostEnvironment) -> Self {
        Self { environment }
    }
}

impl AgentAdapter for CodexAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn discover(&self, environment: &HostEnvironment, overrides: &PathOverrides) -> AgentInstallation {
        scanner::discover(environment, overrides)
    }

    fn scan(
        &self,
        _environment: &HostEnvironment,
        installation: &AgentInstallation,
        previous_states: &[SourceScanState],
        progress: Option<&ProgressCallback>,
    ) -> CoreResult<ScanOutcome> {
        scanner::scan(installation, previous_states, progress)
    }

    fn page(&self, session: &SessionSummary, offset: usize, limit: usize) -> CoreResult<MessagePage> {
        scanner::page(session, offset, limit)
    }

    fn fingerprint(&self, session: &SessionSummary) -> CoreResult<Option<FileFingerprint>> {
        scanner::fingerprint(session)
    }
}
