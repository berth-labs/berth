import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { mockInvoke } from "@/lib/mock";
import type {
  AppInfo,
  AppPreferences,
  AppStatus,
  ContextCopyResult,
  ContextFile,
  ContextKind,
  ContextPreview,
  HarnessApp,
  IndexHealth,
  McpCatalogView,
  McpImportResult,
  MessagePage,
  MigrationJob,
  MigrationJobDetails,
  MigrationOverview,
  MigrationPlan,
  MigrationReport,
  MigrationSelection,
  MigrationValidationResult,
  ProjectSummary,
  RefreshReport,
  SessionBundle,
  SessionListResponse,
  SessionQuery,
  SkillCatalogView,
  SkillMigrationPreview,
  SkillMigrationResult,
  AgentInstallation,
} from "@/lib/types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) return mockInvoke<T>(command, args);
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    if (error instanceof Error) throw error;
    throw new Error(String(error));
  }
}

export function onEvent<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (!isTauri()) return Promise.resolve(() => {});
  return listen<T>(event, (e) => handler(e.payload));
}

export const api = {
  bootstrapApp: () => call<AppStatus>("bootstrap_app"),
  appStatus: () => call<AppStatus>("app_status"),
  refreshIndex: () => call<RefreshReport>("refresh_index"),
  getPreferences: () => call<AppPreferences>("get_preferences"),
  savePreferences: (preferences: AppPreferences) => call<AppPreferences>("save_preferences", { preferences }),
  listInstallations: () => call<AgentInstallation[]>("list_installations"),

  getIndexHealth: () => call<IndexHealth>("get_index_health"),
  startContextIndex: () => call<IndexHealth>("start_context_index"),
  stopContextIndex: () => call<IndexHealth>("stop_context_index"),
  restartContextIndex: () => call<IndexHealth>("restart_context_index"),
  reindexContextIndex: () => call<void>("reindex_context_index"),

  projectsList: () => call<ProjectSummary[]>("projects_list"),
  sessionsQuery: (query: SessionQuery) => call<SessionListResponse>("sessions_query", { query }),
  sessionBundle: (id: string) => call<SessionBundle>("session_bundle", { id }),
  readSessionPage: (sessionId: string, offset: number, limit: number) =>
    call<MessagePage>("read_session_page", { sessionId, offset, limit }),
  resumeSession: (agent: string, originalId: string, projectPath: string) =>
    call<void>("resume_session", { agent, originalId, projectPath }),
  revealPath: (path: string) => call<void>("reveal_path", { path }),
  pickPath: (directories: boolean) => call<string | null>("pick_path", { directories }),

  contextFilesList: () => call<ContextFile[]>("context_files_list"),
  contextPreview: (path: string, kind: ContextKind) => call<ContextPreview>("context_preview", { path, kind }),
  contextCopy: (sourcePath: string, projectPath: string, fileName: string, overwrite: boolean) =>
    call<ContextCopyResult>("context_copy", { sourcePath, projectPath, fileName, overwrite }),

  migrationOverview: (sourceAgent: string, targetAgent: string) =>
    call<MigrationOverview>("migration_overview", { sourceAgent, targetAgent }),
  migrationPlan: (selection: MigrationSelection) => call<MigrationPlan>("migration_plan", { selection }),
  migrationExecute: (plan: MigrationPlan) => call<MigrationReport>("migration_execute", { plan }),
  migrationVerifyExisting: (selection: MigrationSelection) =>
    call<MigrationValidationResult[]>("migration_verify_existing", { selection }),
  migrationJobDetails: (jobId: string) => call<MigrationJobDetails>("migration_job_details", { jobId }),
  migrationRestore: (backupId: string, targetAgent: string) =>
    call<MigrationJob>("migration_restore", { backupId, targetAgent }),

  mcpCatalog: () => call<McpCatalogView>("mcp_catalog"),
  mcpSetEnabled: (serverId: string, harness: HarnessApp, enabled: boolean) =>
    call<McpCatalogView>("mcp_set_enabled", { serverId, harness, enabled }),
  mcpImport: (names?: string[]) => call<McpImportResult>("mcp_import", { names: names ?? null }),

  skillsCatalog: () => call<SkillCatalogView>("skills_catalog"),
  skillSetEnabled: (skillId: string, harness: HarnessApp, enabled: boolean) =>
    call<SkillCatalogView>("skill_set_enabled", { skillId, harness, enabled }),
  skillsMigratePreview: (names?: string[]) => call<SkillMigrationPreview>("skills_migrate_preview", { names: names ?? null }),
  skillsMigrate: (names?: string[]) => call<SkillMigrationResult>("skills_migrate", { names: names ?? null }),

  appInfo: () => call<AppInfo>("app_info"),
};
