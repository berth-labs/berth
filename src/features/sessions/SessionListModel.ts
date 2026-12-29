import { groupByProject, groupByTime } from "@/lib/format";
import type { SessionSummary } from "@/lib/types";

export type SessionGrouping = "project" | "time";

export type ListRow =
  | {
      kind: "header";
      key: string;
      groupId: string;
      name: string;
      count: number;
      icon: "folder" | "clock" | "search";
      pathIsInferred: boolean;
      path: string;
    }
  | {
      kind: "session";
      key: string;
      session: SessionSummary;
      depth: 0 | 1;
      showProject: boolean;
    };

/**
 * Flattens the visible session list into virtualizer rows. Grouped modes emit one header row per
 * group followed by its sessions (with nested subagent rows directly after their parent). Search
 * results use a single flat "Results" section.
 */
export function buildListRows({
  sessions,
  projects,
  grouping,
  showSubagents,
  searchQuery,
}: {
  sessions: SessionSummary[];
  projects: { id: string; name: string; path: string; pathIsInferred: boolean }[];
  grouping: SessionGrouping;
  showSubagents: boolean;
  searchQuery: string;
}): ListRow[] {
  const query = searchQuery.trim();
  if (query) {
    const rows: ListRow[] = [];
    if (sessions.length > 0) {
      rows.push({
        kind: "header",
        key: "header:results",
        groupId: "results",
        name: "Results",
        count: sessions.length,
        icon: "search",
        pathIsInferred: false,
        path: "",
      });
    }
    for (const session of sessions) {
      rows.push({
        kind: "session",
        key: `session:${session.id}`,
        session,
        depth: session.isSubagent ? 1 : 0,
        showProject: true,
      });
    }
    return rows;
  }

  const groups =
    grouping === "project"
      ? groupByProject(sessions, projects, { showSubagents })
      : groupByTime(sessions, { showSubagents });

  const rows: ListRow[] = [];
  for (const group of groups) {
    rows.push({
      kind: "header",
      key: `header:${group.id}`,
      groupId: group.id,
      name: group.name,
      count: group.sessionCount,
      icon: grouping === "project" ? "folder" : "clock",
      pathIsInferred: group.pathIsInferred,
      path: group.path,
    });
    for (const node of group.nodes) {
      rows.push({
        kind: "session",
        key: `session:${node.session.id}`,
        session: node.session,
        depth: node.session.isSubagent ? 1 : 0,
        showProject: grouping === "time",
      });
      for (const child of node.children) {
        rows.push({
          kind: "session",
          key: `session:${child.id}`,
          session: child,
          depth: 1,
          showProject: grouping === "time",
        });
      }
    }
  }
  return rows;
}

export function orderedSessionIds(rows: ListRow[]): string[] {
  const ids: string[] = [];
  for (const row of rows) {
    if (row.kind === "session") ids.push(row.session.id);
  }
  return ids;
}
