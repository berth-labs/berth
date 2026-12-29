// Shared data types mirrored from the Rust core (camelCase JSON).

export type AgentKind = "claude-code" | "opencode" | "zcode" | "codex" | "antigravity";
export type HarnessApp = "claude-code" | "codex" | "opencode" | "zcode" | "antigravity" | "cursor";
export type ThemePreference = "system" | "light" | "dark";
export type ReaderFilter = "all" | "chat" | "changes";
export type SessionSort = "recentActivity" | "title" | "messages";

export const AGENT_KINDS: AgentKind[] = ["claude-code", "opencode", "zcode", "codex", "antigravity"];
export const HARNESS_APPS: HarnessApp[] = ["claude-code", "codex", "opencode", "zcode", "antigravity", "cursor"];

export const AGENT_LABEL: Record<AgentKind, string> = {
  "claude-code": "Claude Code",
  opencode: "OpenCode",
  zcode: "ZCode",
  codex: "Codex",
  antigravity: "Antigravity",
};

export const HARNESS_LABEL: Record<HarnessApp, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  opencode: "OpenCode",
  zcode: "ZCode",
  antigravity: "Antigravity",
  cursor: "Cursor",
};

export const HARNESS_SHORT: Record<HarnessApp, string> = {
  "claude-code": "Claude",
  codex: "Codex",
  opencode: "OpenCode",
  zcode: "ZCode",
  antigravity: "Antigravity",
  cursor: "Cursor",
};

export type InstallationStatus =
  | { kind: "available" }
  | { kind: "notFound" }
  | { kind: "unreadable"; reason: string };

export type LocationSource = "defaultLocation" | "environment" | "override";

export interface AgentInstallation {
  agent: AgentKind;
  rootPath: string | null;
  storePath: string | null;
  status: InstallationStatus;
  detail: string;
  version: string | null;
  schemaSummary: string | null;
  sessionCount: number;
  projectCount: number;
  locationSource: LocationSource;
  scannedAt: string | null;
}

export interface ProjectSummary {
  id: string;
  agent: AgentKind;
  path: string;
  name: string;
  sessionCount: number;
  subagentCount: number;
  lastActivityAt: string | null;
  pathIsInferred: boolean;
  agents: AgentKind[];
}

export interface SessionSummary {
  id: string;
  agent: AgentKind;
  originalId: string;
  projectId: string;
  projectPath: string;
  parentSessionId: string | null;
  isSubagent: boolean;
  subagentType: string | null;
  title: string;
  createdAt: string | null;
  updatedAt: string | null;
  messageCount: number;
  toolCallCount: number;
  model: string | null;
  sourcePath: string | null;
  metadata: Record<string, unknown>;
  searchText: string;
}

export type MessageRole = "user" | "assistant" | "system" | "tool" | "unknown";

export interface ToolCall {
  id: string | null;
  name: string;
  input: unknown;
  status: string | null;
}
export interface ToolResult {
  callId: string | null;
  output: string;
  isError: boolean;
  raw?: unknown;
}
export interface FileReference {
  path: string;
  kind: string | null;
}

export type ContentPart =
  | { type: "text"; text: string }
  | { type: "reasoning"; text: string }
  | { type: "toolCall"; call: ToolCall }
  | { type: "toolResult"; result: ToolResult }
  | { type: "fileReference"; file: FileReference }
  | { type: "unknown"; kind: string; raw: unknown };

export interface Message {
  id: string;
  sessionId: string;
  ordinal: number;
  role: MessageRole;
  timestamp: string | null;
  model: string | null;
  contentParts: ContentPart[];
  metadata: Record<string, unknown>;
}

export interface SourceIssue {
  id: string;
  kind: string;
  detail: string;
  byteOffset: number | null;
  rawPreview: string | null;
}

export interface MessagePage {
  messages: Message[];
  nextOffset: number | null;
  issues: SourceIssue[];
}

export interface PathOverrides {
  claudeCodeRoot: string | null;
  openCodeDatabase: string | null;
  zcodeDatabase: string | null;
  codexHome: string | null;
  antigravityConversations: string | null;
}

export interface AppPreferences {
  theme: ThemePreference;
  autoScanEnabled: boolean;
  scanIntervalMinutes: number;
  backupDirectory: string | null;
  backupRetentionCount: number;
  showSubagentsInExplorer: boolean;
  pathOverrides: PathOverrides;
}

export interface SessionGroupNode {
  session: SessionSummary;
  children: SessionSummary[];
}
export interface SessionGroup {
  id: string;
  name: string;
  path: string;
  pathIsInferred: boolean;
  nodes: SessionGroupNode[];
  sessionCount: number;
  latestActivityAt: string | null;
}

export interface SessionQuery {
  agent?: AgentKind | null;
  projectId?: string | null;
  text?: string;
  includeSubagents?: boolean;
  sort?: SessionSort;
  limit?: number;
}
export interface SessionListResponse {
  sessions: SessionSummary[];
  totalMatches: number;
}

export interface SessionBundle {
  session: SessionSummary;
  parent: SessionSummary | null;
  children: SessionSummary[];
  copiedToOpenCode: boolean;
}

export interface IndexCounts {
  sessions: number;
  mainSessions: number;
  subagents: number;
  projects: number;
  sessionsByAgent: Partial<Record<AgentKind, number>>;
}

export interface IndexHealth {
  status: "stopped" | "starting" | "healthy" | "failed";
  step: string;
  detail: string;
  apiHost: string;
  lastIngestAt: string | null;
  sessionCounts: Record<string, number>;
  logExcerpt: string;
}

export interface RefreshAgentReport {
  agent: AgentKind;
  installation: AgentInstallation;
  sessionCount: number;
  filesScanned: number;
  filesReused: number;
  error: string | null;
}
export interface RefreshReport {
  agents: RefreshAgentReport[];
  totalSessions: number;
  finishedAt: string;
}

export interface AppStatus {
  startup: "loading" | "ready" | "blocked" | "failed";
  message: string | null;
  preferences: AppPreferences;
  indexHealth: IndexHealth;
  installations: AgentInstallation[];
}

export type ContextKind = "instructions" | "memory" | "rule" | "settings" | "configuration";
export interface ContextFile {
  path: string;
  displayName: string;
  agent: AgentKind | null;
  kind: ContextKind;
  projectPath: string | null;
  sizeBytes: number;
  modifiedAt: string | null;
}
export interface ContextPreview {
  text: string;
  truncated: boolean;
  isReadable: boolean;
}
export interface ContextCopyResult {
  source: string;
  destination: string;
  previousVersionBackup: string | null;
}

// Migration

export interface MigrationSelection {
  sourceAgent: AgentKind;
  targetAgent: AgentKind;
  selectedSessionIds: string[];
}

export interface PlannedSession {
  id: string;
  originId: string;
  title: string;
  projectPath: string;
  isSubagent: boolean;
  parentSourceId: string | null;
  inclusionReason: "selected" | "subagentOfSelected" | "requiredParent";
  expectedMessageCount: number;
  expectedUserPromptCount: number;
  expectedToolCallCount: number;
  sourcePath: string;
}

export interface AlreadyMigratedSession {
  id: string;
  originId: string;
  title: string;
  targetSessionId: string;
  sourceMessageCount: number;
  targetMessageCount: number;
  sourceIsNewer: boolean;
}

export interface PlanIssue {
  severity: "info" | "warning" | "blocker";
  code: string;
  message: string;
}

export interface LegacyCounts {
  projects: number;
  sessions: number;
  messages: number;
  userMessages: number;
  parts: number;
  toolCalls: number;
}

export interface MigrationPlan {
  id: string;
  createdAt: string;
  selection: MigrationSelection;
  sessionsToMigrate: PlannedSession[];
  alreadyMigrated: AlreadyMigratedSession[];
  issues: PlanIssue[];
  sourceRoot: string;
  destinationDatabase: string;
  destinationSignature: string;
  sourceFingerprints: Record<string, unknown>;
  expected: LegacyCounts;
  skipped: Record<string, number>;
  canExecute: boolean;
}

export type MigrationJobStatus =
  | "backingUp"
  | "migrating"
  | "verifying"
  | "succeeded"
  | "succeededWithWarnings"
  | "failed"
  | "failedVerification"
  | "restored";

export interface MigrationValidationResult {
  id: string;
  jobId: string;
  check: string;
  severity: "error" | "warning" | "info";
  passed: boolean;
  detail: string;
}

export interface SessionMapping {
  id: string;
  jobId: string;
  sourceAgent: AgentKind;
  sourceSessionId: string;
  targetAgent: AgentKind;
  targetSessionId: string | null;
  status: "verified" | "unverified" | "failed";
  verifiedAt: string | null;
}

export interface BackupRecord {
  id: string;
  createdAt: string;
  originalPath: string;
  backupPath: string;
  sizeBytes: number;
  sha256: string;
  integrityResult: string;
  sessionCount: number;
  messageCount: number;
  jobId: string | null;
  restoredAt: string | null;
}

export interface MigrationJob {
  id: string;
  createdAt: string;
  finishedAt: string | null;
  status: MigrationJobStatus;
  selection: MigrationSelection;
  planId: string;
  sessionCount: number;
  writerVersion: string | null;
  operation: string;
  stdoutExcerpt: string;
  stderrExcerpt: string;
  backupId: string | null;
  summary: string;
}

export interface MigrationReport {
  job: MigrationJob;
  mappings: SessionMapping[];
  validations: MigrationValidationResult[];
  backup: BackupRecord | null;
  publishWarning: string | null;
}

export interface WriterStatus {
  isReady: boolean;
  detail: string;
  writerVersion: string;
}

export interface MigrationOverview {
  sourceAgent: AgentKind;
  targetAgent: AgentKind;
  sourceRoot: string | null;
  destinationPath: string | null;
  destinationStatus: InstallationStatus;
  writerStatus: WriterStatus | null;
  destinationRunning: string[];
  copiesAtDestination: string[];
  jobs: MigrationJob[];
  backups: BackupRecord[];
  backupRoot: string;
}

export interface MigrationJobDetails {
  validations: MigrationValidationResult[];
  mappings: SessionMapping[];
}

// Harness: MCP

export type McpScopeKind = "global" | "project";
export interface McpScope {
  harness: HarnessApp;
  scope: McpScopeKind;
  projectPath: string | null;
}
export interface McpVariantView {
  harness: HarnessApp;
  scope: McpScopeKind;
  projectPath: string | null;
  maskedConfig: string;
}
export interface McpServerView {
  id: string;
  name: string;
  transport: string;
  command: string | null;
  url: string | null;
  preview: string;
  enabled: Record<string, boolean>;
  maskedConfig: string;
  variants: McpVariantView[];
  required: boolean;
}
export interface UnmanagedMcpView {
  name: string;
  transport: string;
  preview: string;
  command: string | null;
  url: string | null;
  harnesses: HarnessApp[];
  scopes: McpScope[];
  maskedConfig: string;
  hasVariants: boolean;
}
export interface McpCatalogView {
  managed: McpServerView[];
  unmanaged: UnmanagedMcpView[];
  installedHarnesses: HarnessApp[];
}
export interface ImportFailure {
  name: string;
  message: string;
}
export interface McpImportResult {
  imported: string[];
  skipped: string[];
  failed: ImportFailure[];
}

// Harness: Skills

export interface SkillSourceView {
  harness: HarnessApp;
  path: string;
  resolvedPath: string | null;
  isSymlink: boolean;
  valid: boolean;
  contentHash: string | null;
}
export interface UnmanagedSkillView {
  name: string;
  description: string | null;
  version: string | null;
  harnesses: HarnessApp[];
  sources: SkillSourceView[];
  hasConflict: boolean;
}
export interface BrokenSkillLinkView {
  harness: HarnessApp;
  name: string;
  linkPath: string;
  target: string | null;
}
export interface ManagedSkillView {
  id: string;
  name: string;
  version: string;
  description: string | null;
  enabled: Record<string, boolean>;
  sourceHarnesses: HarnessApp[];
  managedPath: string;
  required: boolean;
}
export interface SkillCatalogView {
  managed: ManagedSkillView[];
  unmanaged: UnmanagedSkillView[];
  brokenLinks: BrokenSkillLinkView[];
  installedHarnesses: HarnessApp[];
}
export interface SkillMigrationPreviewItem {
  name: string;
  sources: SkillSourceView[];
  harnesses: HarnessApp[];
  hasConflict: boolean;
  action: "create" | "adopt" | "conflict" | "skip";
  detail: string | null;
}
export interface SkillMigrationPreview {
  items: SkillMigrationPreviewItem[];
  conflicts: string[];
  brokenCount: number;
  totalValid: number;
}
export interface SkillMigrationResult {
  migrated: string[];
  adoptedHarnesses: Record<string, HarnessApp[]>;
  skippedConflicts: string[];
  skippedBroken: number;
  failed: ImportFailure[];
}

export interface AppInfo {
  version: string;
  indexDatabasePath: string;
  backupDirectory: string;
  defaultBackupDirectory: string;
}
