import { basename } from "@/lib/format";
import { HARNESS_APPS, type HarnessApp, type McpScope, type McpScopeKind, type McpServerView, type UnmanagedMcpView } from "@/lib/types";

export type McpView = "all" | "managed" | "unmanaged";
export type McpHarnessFilter = HarnessApp | "all";

export type McpSelection =
  | { kind: "managed"; id: string }
  | { kind: "unmanaged"; name: string };

export function matchesManagedServer(
  server: McpServerView,
  query: string,
  harness: McpHarnessFilter,
): boolean {
  const q = query.trim().toLowerCase();
  if (q) {
    const haystack = [server.name, server.transport, server.command ?? "", server.url ?? "", server.preview]
      .join(" ")
      .toLowerCase();
    if (!haystack.includes(q)) return false;
  }
  if (harness === "all") return true;
  return server.enabled[harness] === true || server.variants.some((variant) => variant.harness === harness);
}

export function matchesUnmanagedServer(
  server: UnmanagedMcpView,
  query: string,
  harness: McpHarnessFilter,
): boolean {
  const q = query.trim().toLowerCase();
  if (q) {
    const haystack = [
      server.name,
      server.transport,
      server.command ?? "",
      server.url ?? "",
      server.preview,
      ...server.scopes.map((scope) => scope.projectPath ?? ""),
    ]
      .join(" ")
      .toLowerCase();
    if (!haystack.includes(q)) return false;
  }
  if (harness === "all") return true;
  return server.harnesses.includes(harness) || server.scopes.some((scope) => scope.harness === harness);
}

export function enabledHarnesses(server: McpServerView): HarnessApp[] {
  return HARNESS_APPS.filter((harness) => server.enabled[harness] === true);
}

export interface ScopeSummaryItem {
  key: string;
  scope: McpScopeKind;
  projectPath: string | null;
  label: string;
  title: string;
}

export function summarizeScopes(scopes: McpScope[]): ScopeSummaryItem[] {
  const items: ScopeSummaryItem[] = [];
  if (scopes.some((scope) => scope.scope === "global")) {
    items.push({
      key: "global",
      scope: "global",
      projectPath: null,
      label: "Global",
      title: "Global configuration",
    });
  }
  const seen = new Set<string>();
  for (const scope of scopes) {
    if (scope.scope !== "project") continue;
    const path = scope.projectPath ?? "";
    if (seen.has(path)) continue;
    seen.add(path);
    items.push({
      key: `project:${path}`,
      scope: "project",
      projectPath: scope.projectPath,
      label: `Project · ${basename(path) || "project"}`,
      title: path || "Project configuration",
    });
  }
  return items;
}
