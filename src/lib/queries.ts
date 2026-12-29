import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { api } from "@/lib/api";
import type { AppPreferences, ContextKind, HarnessApp, MigrationPlan, MigrationSelection, SessionQuery } from "@/lib/types";
import { useAppStore } from "@/stores/app";

export const queryKeys = {
  installations: ["installations"] as const,
  projects: ["projects"] as const,
  sessions: (query: SessionQuery) => ["sessions", query] as const,
  sessionBundle: (id: string) => ["session-bundle", id] as const,
  contextFiles: ["context-files"] as const,
  contextPreview: (path: string, kind: ContextKind) => ["context-preview", path, kind] as const,
  mcp: ["mcp-catalog"] as const,
  skills: ["skills-catalog"] as const,
  migrationOverview: (source: string, target: string) => ["migration-overview", source, target] as const,
  migrationJobDetails: (jobId: string) => ["migration-job-details", jobId] as const,
  appInfo: ["app-info"] as const,
};

export function useInstallations() {
  return useQuery({ queryKey: queryKeys.installations, queryFn: () => api.listInstallations() });
}

export function useProjects() {
  return useQuery({ queryKey: queryKeys.projects, queryFn: () => api.projectsList() });
}

export function useSessions(query: SessionQuery) {
  return useQuery({ queryKey: queryKeys.sessions(query), queryFn: () => api.sessionsQuery(query), placeholderData: (prev) => prev });
}

export function useSessionBundle(id: string | null) {
  return useQuery({
    queryKey: queryKeys.sessionBundle(id ?? ""),
    queryFn: () => api.sessionBundle(id as string),
    enabled: Boolean(id),
  });
}

export function useContextFiles() {
  return useQuery({ queryKey: queryKeys.contextFiles, queryFn: () => api.contextFilesList() });
}

export function useContextPreview(path: string | null, kind: ContextKind | null) {
  return useQuery({
    queryKey: queryKeys.contextPreview(path ?? "", kind ?? "instructions"),
    queryFn: () => api.contextPreview(path as string, kind as ContextKind),
    enabled: Boolean(path && kind),
  });
}

export function useMcpCatalog() {
  return useQuery({ queryKey: queryKeys.mcp, queryFn: () => api.mcpCatalog() });
}

export function useSkillsCatalog() {
  return useQuery({ queryKey: queryKeys.skills, queryFn: () => api.skillsCatalog() });
}

export function useMigrationOverview(sourceAgent: string, targetAgent: string) {
  return useQuery({
    queryKey: queryKeys.migrationOverview(sourceAgent, targetAgent),
    queryFn: () => api.migrationOverview(sourceAgent, targetAgent),
  });
}

export function useAppInfo() {
  return useQuery({ queryKey: queryKeys.appInfo, queryFn: () => api.appInfo() });
}

export async function runRefresh(queryClient: ReturnType<typeof useQueryClient>) {
  const store = useAppStore.getState();
  if (store.isRefreshing) return;
  store.setRefreshing(true);
  store.clearProgress();
  try {
    const report = await api.refreshIndex();
    store.setLastRefresh(report.finishedAt);
    const failures = report.agents.filter((a) => a.error);
    if (failures.length > 0) {
      toast.warning("Some sources could not be scanned", {
        description: failures.map((f) => `${f.agent}: ${f.error}`).join("\n"),
      });
    }
    await queryClient.invalidateQueries();
  } catch (error) {
    toast.error("Refresh failed", { description: error instanceof Error ? error.message : String(error) });
  } finally {
    store.setRefreshing(false);
    store.clearProgress();
  }
}

export function useRefreshIndex() {
  const queryClient = useQueryClient();
  return useMutation({ mutationFn: () => runRefresh(queryClient) });
}

export function useSavePreferences() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (prefs: AppPreferences) => {
      const saved = await api.savePreferences(prefs);
      const previous = useAppStore.getState().preferences;
      useAppStore.getState().setPreferences(saved);
      if (
        previous &&
        (previous.pathOverrides.claudeCodeRoot !== saved.pathOverrides.claudeCodeRoot ||
          previous.pathOverrides.openCodeDatabase !== saved.pathOverrides.openCodeDatabase ||
          previous.pathOverrides.zcodeDatabase !== saved.pathOverrides.zcodeDatabase ||
          previous.pathOverrides.codexHome !== saved.pathOverrides.codexHome ||
          previous.pathOverrides.antigravityConversations !== saved.pathOverrides.antigravityConversations)
      ) {
        void runRefresh(queryClient);
      }
      return saved;
    },
    onError: (error) => toast.error("Preferences could not be saved", { description: String(error) }),
  });
}

export function useMcpSetEnabled() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { serverId: string; harness: HarnessApp; enabled: boolean }) =>
      api.mcpSetEnabled(vars.serverId, vars.harness, vars.enabled),
    onSuccess: (data) => {
      queryClient.setQueryData(queryKeys.mcp, data);
    },
    onError: (error) => {
      toast.error("Could not update MCP server", { description: String(error) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.mcp });
    },
  });
}

export function useMcpImport() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (names?: string[]) => api.mcpImport(names),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: queryKeys.mcp }),
    onError: (error) => toast.error("Import failed", { description: String(error) }),
  });
}

export function useSkillSetEnabled() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (vars: { skillId: string; harness: HarnessApp; enabled: boolean }) =>
      api.skillSetEnabled(vars.skillId, vars.harness, vars.enabled),
    onSuccess: (data) => queryClient.setQueryData(queryKeys.skills, data),
    onError: (error) => {
      toast.error("Could not update skill", { description: String(error) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.skills });
    },
  });
}

export function useSkillsMigrate() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (names?: string[]) => api.skillsMigrate(names),
    onSuccess: (result) => {
      queryClient.invalidateQueries({ queryKey: queryKeys.skills });
      if (result.migrated.length > 0) {
        toast.success(`Migrated ${result.migrated.length} skill${result.migrated.length === 1 ? "" : "s"}`, {
          description: result.skippedConflicts.length
            ? `${result.skippedConflicts.length} conflict(s) left for review.`
            : "Managed copies are ready in ~/.berth/skills.",
        });
      }
      if (result.failed.length > 0) {
        toast.error(`${result.failed.length} skill(s) failed to migrate`, {
          description: result.failed.map((f) => `${f.name}: ${f.message}`).join("\n"),
        });
      }
    },
    onError: (error) => toast.error("Migration failed", { description: String(error) }),
  });
}

export function useMigrationPlan() {
  return useMutation({ mutationFn: (selection: MigrationSelection) => api.migrationPlan(selection) });
}

export function useMigrationExecute() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (plan: MigrationPlan) => api.migrationExecute(plan),
    onSuccess: () => {
      queryClient.invalidateQueries();
    },
    onError: (error) => toast.error("Migration failed", { description: String(error) }),
  });
}
