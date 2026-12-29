use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AgentKind {
    #[serde(rename = "claude-code")]
    ClaudeCode,
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "zcode")]
    Zcode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "antigravity")]
    Antigravity,
}

impl AgentKind {
    pub const ALL: [AgentKind; 5] = [
        AgentKind::ClaudeCode,
        AgentKind::OpenCode,
        AgentKind::Zcode,
        AgentKind::Codex,
        AgentKind::Antigravity,
    ];

    pub fn raw(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude-code",
            AgentKind::OpenCode => "opencode",
            AgentKind::Zcode => "zcode",
            AgentKind::Codex => "codex",
            AgentKind::Antigravity => "antigravity",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::OpenCode => "OpenCode",
            AgentKind::Zcode => "ZCode",
            AgentKind::Codex => "Codex",
            AgentKind::Antigravity => "Antigravity",
        }
    }

    pub fn from_raw(value: &str) -> Option<AgentKind> {
        match value {
            "claude-code" => Some(AgentKind::ClaudeCode),
            "opencode" => Some(AgentKind::OpenCode),
            "zcode" => Some(AgentKind::Zcode),
            "codex" => Some(AgentKind::Codex),
            "antigravity" => Some(AgentKind::Antigravity),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum InstallationStatus {
    Available,
    NotFound,
    Unreadable { reason: String },
}

impl InstallationStatus {
    pub fn is_available(&self) -> bool {
        matches!(self, InstallationStatus::Available)
    }

    pub fn label(&self) -> &'static str {
        match self {
            InstallationStatus::Available => "Available",
            InstallationStatus::NotFound => "Not found",
            InstallationStatus::Unreadable { .. } => "Unreadable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LocationSource {
    #[default]
    DefaultLocation,
    Environment,
    Override,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInstallation {
    pub agent: AgentKind,
    pub root_path: Option<String>,
    pub store_path: Option<String>,
    pub status: InstallationStatus,
    pub detail: String,
    pub version: Option<String>,
    pub schema_summary: Option<String>,
    pub session_count: usize,
    pub project_count: usize,
    pub location_source: LocationSource,
    pub scanned_at: Option<DateTime<Utc>>,
}

impl AgentInstallation {
    pub fn new(agent: AgentKind) -> Self {
        Self {
            agent,
            root_path: None,
            store_path: None,
            status: InstallationStatus::NotFound,
            detail: String::new(),
            version: None,
            schema_summary: None,
            session_count: 0,
            project_count: 0,
            location_source: LocationSource::DefaultLocation,
            scanned_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub id: String,
    pub agent: AgentKind,
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub session_count: usize,
    #[serde(default)]
    pub subagent_count: usize,
    pub last_activity_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub path_is_inferred: bool,
    #[serde(default)]
    pub agents: Vec<AgentKind>,
}

impl ProjectSummary {
    pub fn project_id(path: &str) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(format!("project\u{0}{path}").as_bytes());
        let hex = hex::encode(digest);
        format!("project:{}", &hex[..16])
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub agent: AgentKind,
    pub original_id: String,
    pub project_id: String,
    pub project_path: String,
    pub parent_session_id: Option<String>,
    #[serde(default)]
    pub is_subagent: bool,
    pub subagent_type: Option<String>,
    pub title: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub message_count: usize,
    #[serde(default)]
    pub tool_call_count: usize,
    pub model: Option<String>,
    pub source_path: Option<String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, Value>,
    #[serde(default)]
    pub search_text: String,
}

impl SessionSummary {
    pub fn composite_id(agent: AgentKind, original_id: &str) -> String {
        format!("{}:{}", agent.raw(), original_id)
    }

    pub fn new(agent: AgentKind, original_id: String, project_id: String, project_path: String, title: String) -> Self {
        let id = Self::composite_id(agent, &original_id);
        Self {
            id,
            agent,
            original_id,
            project_id,
            project_path,
            parent_session_id: None,
            is_subagent: false,
            subagent_type: None,
            title,
            created_at: None,
            updated_at: None,
            message_count: 0,
            tool_call_count: 0,
            model: None,
            source_path: None,
            metadata: BTreeMap::new(),
            search_text: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    User,
    Assistant,
    System,
    Tool,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub input: Value,
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub call_id: Option<String>,
    pub output: String,
    #[serde(default)]
    pub is_error: bool,
    pub raw: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileReference {
    pub path: String,
    pub kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ContentPart {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "reasoning")]
    Reasoning { text: String },
    #[serde(rename = "toolCall")]
    ToolCall { call: ToolCall },
    #[serde(rename = "toolResult")]
    ToolResult { result: ToolResult },
    #[serde(rename = "fileReference")]
    FileReference { file: FileReference },
    #[serde(rename = "unknown")]
    Unknown { kind: String, raw: Value },
}

impl ContentPart {
    pub fn text(text: impl Into<String>) -> Self {
        ContentPart::Text { text: text.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub session_id: String,
    pub ordinal: usize,
    pub role: MessageRole,
    pub timestamp: Option<DateTime<Utc>>,
    pub model: Option<String>,
    #[serde(default)]
    pub content_parts: Vec<ContentPart>,
    #[serde(default)]
    pub metadata: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceIssue {
    pub id: String,
    pub kind: String,
    pub detail: String,
    pub byte_offset: Option<u64>,
    pub raw_preview: Option<String>,
}

impl SourceIssue {
    pub fn new(kind: impl Into<String>, detail: impl Into<String>, byte_offset: Option<u64>, raw_preview: Option<String>) -> Self {
        let kind = kind.into();
        let detail = detail.into();
        let id = format!("{}:{}", byte_offset.unwrap_or(0), kind);
        Self { id, kind, detail, byte_offset, raw_preview }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagePage {
    pub messages: Vec<Message>,
    pub next_offset: Option<usize>,
    #[serde(default)]
    pub issues: Vec<SourceIssue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileFingerprint {
    pub path: String,
    pub size: i64,
    #[serde(default)]
    pub modified_at: Option<DateTime<Utc>>,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathOverrides {
    pub claude_code_root: Option<String>,
    pub open_code_database: Option<String>,
    pub zcode_database: Option<String>,
    pub codex_home: Option<String>,
    pub antigravity_conversations: Option<String>,
}

impl Default for PathOverrides {
    fn default() -> Self {
        Self {
            claude_code_root: None,
            open_code_database: None,
            zcode_database: None,
            codex_home: None,
            antigravity_conversations: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPreferences {
    #[serde(default)]
    pub theme: ThemePreference,
    #[serde(default = "default_true")]
    pub auto_scan_enabled: bool,
    #[serde(default = "default_scan_interval")]
    pub scan_interval_minutes: u32,
    #[serde(default)]
    pub backup_directory: Option<String>,
    #[serde(default = "default_retention")]
    pub backup_retention_count: u32,
    #[serde(default = "default_true")]
    pub show_subagents_in_explorer: bool,
    #[serde(default)]
    pub path_overrides: PathOverrides,
}

fn default_scan_interval() -> u32 { 5 }
fn default_retention() -> u32 { 10 }

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            auto_scan_enabled: true,
            scan_interval_minutes: 5,
            backup_directory: None,
            backup_retention_count: 10,
            show_subagents_in_explorer: true,
            path_overrides: PathOverrides::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceScanState {
    pub source_path: String,
    pub session_id: String,
    pub size: i64,
    pub modified_at: DateTime<Utc>,
    pub head_digest: String,
    pub offset: u64,
    #[serde(default)]
    pub state_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanOutcome {
    #[serde(default)]
    pub sessions: Vec<SessionSummary>,
    #[serde(default)]
    pub projects: Vec<ProjectSummary>,
    #[serde(default)]
    pub source_states: Vec<SourceScanState>,
    #[serde(default)]
    pub issues: Vec<SourceIssue>,
    #[serde(default)]
    pub files_scanned: usize,
    #[serde(default)]
    pub files_reused: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContextKind {
    Instructions,
    Memory,
    Rule,
    Settings,
    Configuration,
}

impl ContextKind {
    pub fn label(self) -> &'static str {
        match self {
            ContextKind::Instructions => "Instructions",
            ContextKind::Memory => "Memory",
            ContextKind::Rule => "Rule",
            ContextKind::Settings => "Settings",
            ContextKind::Configuration => "Configuration",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextFile {
    pub path: String,
    pub display_name: String,
    pub agent: Option<AgentKind>,
    pub kind: ContextKind,
    pub project_path: Option<String>,
    pub size_bytes: i64,
    pub modified_at: Option<DateTime<Utc>>,
}

impl ContextFile {
    pub fn is_copyable_instruction(&self) -> bool {
        self.kind == ContextKind::Instructions && (self.display_name == "CLAUDE.md" || self.display_name == "AGENTS.md")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPreview {
    pub text: String,
    pub truncated: bool,
    pub is_readable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCopyResult {
    pub source: String,
    pub destination: String,
    pub previous_version_backup: Option<String>,
}

// MARK: - Migration models

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationSelection {
    pub source_agent: AgentKind,
    pub target_agent: AgentKind,
    pub selected_session_ids: Vec<String>,
}

impl Default for MigrationSelection {
    fn default() -> Self {
        Self { source_agent: AgentKind::ClaudeCode, target_agent: AgentKind::OpenCode, selected_session_ids: vec![] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InclusionReason {
    Selected,
    SubagentOfSelected,
    RequiredParent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedSession {
    pub id: String,
    pub origin_id: String,
    pub title: String,
    pub project_path: String,
    #[serde(default)]
    pub is_subagent: bool,
    pub parent_source_id: Option<String>,
    pub inclusion_reason: InclusionReason,
    #[serde(default)]
    pub expected_message_count: usize,
    #[serde(default)]
    pub expected_user_prompt_count: usize,
    #[serde(default)]
    pub expected_tool_call_count: usize,
    #[serde(default)]
    pub source_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlreadyMigratedSession {
    pub id: String,
    pub origin_id: String,
    pub title: String,
    pub target_session_id: String,
    #[serde(default)]
    pub source_message_count: usize,
    #[serde(default)]
    pub target_message_count: usize,
    #[serde(default)]
    pub source_is_newer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanIssueSeverity {
    Info,
    Warning,
    Blocker,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanIssue {
    pub severity: PlanIssueSeverity,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyCounts {
    #[serde(default)]
    pub projects: usize,
    #[serde(default)]
    pub sessions: usize,
    #[serde(default)]
    pub messages: usize,
    #[serde(default)]
    pub user_messages: usize,
    #[serde(default)]
    pub parts: usize,
    #[serde(default)]
    pub tool_calls: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlan {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub selection: MigrationSelection,
    pub sessions_to_migrate: Vec<PlannedSession>,
    pub already_migrated: Vec<AlreadyMigratedSession>,
    pub issues: Vec<PlanIssue>,
    pub source_root: String,
    pub destination_database: String,
    pub destination_signature: String,
    #[serde(default)]
    pub source_fingerprints: BTreeMap<String, FileFingerprint>,
    pub expected: LegacyCounts,
    #[serde(default)]
    pub skipped: BTreeMap<String, usize>,
    #[serde(default)]
    pub can_execute: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MigrationJobStatus {
    BackingUp,
    Migrating,
    Verifying,
    Succeeded,
    SucceededWithWarnings,
    Failed,
    FailedVerification,
    Restored,
}

impl MigrationJobStatus {
    pub fn label(self) -> &'static str {
        match self {
            MigrationJobStatus::BackingUp => "Backing up",
            MigrationJobStatus::Migrating => "Migrating",
            MigrationJobStatus::Verifying => "Verifying",
            MigrationJobStatus::Succeeded => "Succeeded",
            MigrationJobStatus::SucceededWithWarnings => "Succeeded with warnings",
            MigrationJobStatus::Failed => "Failed",
            MigrationJobStatus::FailedVerification => "Failed verification",
            MigrationJobStatus::Restored => "Restored from backup",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ValidationSeverity {
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationValidationResult {
    pub id: String,
    pub job_id: String,
    pub check: String,
    pub severity: ValidationSeverity,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MappingStatus {
    Verified,
    Unverified,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMapping {
    pub id: String,
    pub job_id: String,
    pub source_agent: AgentKind,
    pub source_session_id: String,
    pub target_agent: AgentKind,
    pub target_session_id: Option<String>,
    pub status: MappingStatus,
    pub verified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub original_path: String,
    pub backup_path: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub integrity_result: String,
    pub session_count: usize,
    pub message_count: usize,
    pub job_id: Option<String>,
    pub restored_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationJob {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub status: MigrationJobStatus,
    pub selection: MigrationSelection,
    pub plan_id: String,
    pub session_count: usize,
    pub writer_version: Option<String>,
    pub operation: String,
    pub stdout_excerpt: String,
    pub stderr_excerpt: String,
    pub backup_id: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub job: MigrationJob,
    pub mappings: Vec<SessionMapping>,
    pub validations: Vec<MigrationValidationResult>,
    pub backup: Option<BackupRecord>,
    #[serde(default)]
    pub publish_warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriterStatus {
    pub is_ready: bool,
    pub detail: String,
    pub writer_version: String,
}
