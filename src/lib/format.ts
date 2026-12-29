import type { AgentKind, ContentPart, Message, SessionGroup, SessionGroupNode, SessionSummary } from "@/lib/types";

export function plural(count: number, singular: string, pluralForm?: string): string {
  return `${count} ${count === 1 ? singular : pluralForm ?? `${singular}s`}`;
}

export function sessionsLabel(count: number): string {
  return plural(count, "session");
}
export function messagesLabel(count: number): string {
  return plural(count, "message");
}
export function toolCallsLabel(count: number): string {
  return plural(count, "tool call");
}
export function recordsLabel(count: number): string {
  return plural(count, "record");
}

export function filesSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let value = bytes / 1024;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value >= 10 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}

export function relativeTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "—";
  const diff = date.getTime() - Date.now();
  const abs = Math.abs(diff);
  const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
  if (abs < 60_000) return rtf.format(Math.round(diff / 1000), "second");
  if (abs < 3_600_000) return rtf.format(Math.round(diff / 60_000), "minute");
  if (abs < 86_400_000) return rtf.format(Math.round(diff / 3_600_000), "hour");
  if (abs < 2_592_000_000) return rtf.format(Math.round(diff / 86_400_000), "day");
  if (abs < 31_536_000_000) return rtf.format(Math.round(diff / 2_592_000_000), "month");
  return rtf.format(Math.round(diff / 31_536_000_000), "year");
}

export function absoluteDateTime(iso: string | null | undefined): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "—";
  return date.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

export function shortTime(iso: string | null | undefined): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
}

export function shortDay(iso: string | null | undefined): string {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

export function dateRangeLabel(createdAt: string | null, updatedAt: string | null): string | null {
  if (!createdAt && !updatedAt) return null;
  const start = createdAt ? new Date(createdAt) : null;
  const end = updatedAt ? new Date(updatedAt) : null;
  if (start && end && start.toDateString() === end.toDateString()) {
    return `${shortDay(createdAt)} · ${shortTime(createdAt)}–${shortTime(updatedAt)}`;
  }
  if (start && end) return `${shortDay(createdAt)} → ${shortDay(updatedAt)}`;
  return shortDay(createdAt ?? updatedAt);
}

export function abbreviatePath(path: string, home = "/Users/"): string {
  if (!path) return "";
  const match = /^\/Users\/[^/]+/.exec(path);
  if (match) return `~${path.slice(match[0].length)}`;
  if (path.startsWith(home)) return `~${path.slice(home.length)}`;
  return path;
}

export function basename(path: string): string {
  if (!path) return "";
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
}

export function parentPath(path: string): string {
  if (!path) return "";
  const trimmed = path.replace(/\/+$/, "");
  const idx = trimmed.lastIndexOf("/");
  return idx > 0 ? trimmed.slice(0, idx) : "/";
}

export function resumeCommand(agent: AgentKind, originalId: string): string | null {
  switch (agent) {
    case "claude-code":
      return `claude --resume ${shellQuote(originalId)}`;
    case "opencode":
      return `opencode --session ${shellQuote(originalId)}`;
    case "codex":
      return `codex resume ${shellQuote(originalId)}`;
    case "antigravity":
      return `antigravity --resume ${shellQuote(originalId)}`;
    case "zcode":
      return null;
  }
}

export function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

export function sessionMetaLabel(session: Pick<SessionSummary, "messageCount" | "toolCallCount">): string {
  return `${messagesLabel(session.messageCount)} · ${toolCallsLabel(session.toolCallCount)}`;
}

export function hostOfUrl(url: string | null | undefined): string {
  if (!url) return "";
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export interface GroupSessionOptions {
  showSubagents: boolean;
}

export function groupByProject(
  sessions: SessionSummary[],
  projects: { id: string; name: string; path: string; pathIsInferred: boolean }[],
  options: GroupSessionOptions,
): SessionGroup[] {
  const projectMap = new Map(projects.map((p) => [p.id, p]));
  const mainIds = new Set(sessions.filter((s) => !s.isSubagent).map((s) => s.id));
  const childrenByParent = new Map<string, SessionSummary[]>();
  if (options.showSubagents) {
    for (const s of sessions) {
      if (s.isSubagent && s.parentSessionId && mainIds.has(s.parentSessionId)) {
        const list = childrenByParent.get(s.parentSessionId) ?? [];
        list.push(s);
        childrenByParent.set(s.parentSessionId, list);
      }
    }
  }
  const nodesByProject = new Map<string, SessionGroupNode[]>();
  for (const session of sessions) {
    if (!session.isSubagent) {
      const node = {
        session,
        children: options.showSubagents ? (childrenByParent.get(session.id) ?? []) : [],
      };
      const list = nodesByProject.get(session.projectId) ?? [];
      list.push(node);
      nodesByProject.set(session.projectId, list);
    } else if (options.showSubagents) {
      const missingParent = !session.parentSessionId || !mainIds.has(session.parentSessionId);
      if (missingParent) {
        const list = nodesByProject.get(session.projectId) ?? [];
        list.push({ session, children: [] });
        nodesByProject.set(session.projectId, list);
      }
    }
  }
  const groups: SessionGroup[] = [];
  for (const [projectId, nodes] of nodesByProject) {
    const project = projectMap.get(projectId);
    const path = nodes[0]?.session.projectPath ?? project?.path ?? "";
    const name = project?.name ?? basename(path);
    const all = nodes.flatMap((n) => [n.session, ...n.children]);
    const latest = all
      .map((s) => s.updatedAt ?? s.createdAt)
      .filter((v): v is string => Boolean(v))
      .sort()
      .at(-1) ?? null;
    groups.push({
      id: projectId,
      name,
      path,
      pathIsInferred: project?.pathIsInferred ?? false,
      nodes,
      sessionCount: nodes.reduce((acc, n) => acc + 1 + n.children.length, 0),
      latestActivityAt: latest,
    });
  }
  groups.sort((a, b) => {
    const da = a.latestActivityAt ? Date.parse(a.latestActivityAt) : 0;
    const db = b.latestActivityAt ? Date.parse(b.latestActivityAt) : 0;
    return db - da || a.name.localeCompare(b.name) || a.id.localeCompare(b.id);
  });
  return groups;
}

export function groupByTime(sessions: SessionSummary[], options: GroupSessionOptions): SessionGroup[] {
  const visible = options.showSubagents ? sessions : sessions.filter((s) => !s.isSubagent);
  const byDay = new Map<string, { day: Date; nodes: SessionGroupNode[] }>();
  const unknown: SessionGroupNode[] = [];
  for (const session of visible) {
    const iso = session.updatedAt ?? session.createdAt;
    if (!iso) {
      unknown.push({ session, children: [] });
      continue;
    }
    const day = new Date(iso);
    const key = `${day.getFullYear()}-${day.getMonth()}-${day.getDate()}`;
    const entry = byDay.get(key) ?? { day: new Date(day.getFullYear(), day.getMonth(), day.getDate()), nodes: [] };
    entry.nodes.push({ session, children: [] });
    byDay.set(key, entry);
  }
  const groups: SessionGroup[] = [...byDay.values()]
    .sort((a, b) => b.day.getTime() - a.day.getTime())
    .map(({ day, nodes }) => ({
      id: `day-${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, "0")}-${String(day.getDate()).padStart(2, "0")}`,
      name: day.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" }),
      path: "",
      pathIsInferred: false,
      nodes,
      sessionCount: nodes.length,
      latestActivityAt: day.toISOString(),
    }));
  if (unknown.length) {
    groups.push({
      id: "unknown",
      name: "Unknown date",
      path: "",
      pathIsInferred: false,
      nodes: unknown,
      sessionCount: unknown.length,
      latestActivityAt: null,
    });
  }
  return groups;
}

export function partitionContent(parts: ContentPart[]) {
  const texts: string[] = [];
  const reasoning: string[] = [];
  const files: string[] = [];
  const unknown: string[] = [];
  const calls: { id: string | null; name: string; input: unknown; status: string | null }[] = [];
  const results = new Map<string, { output: string; isError: boolean }>();
  for (const part of parts) {
    if (part.type === "text" && part.text) texts.push(part.text);
    else if (part.type === "reasoning" && part.text) reasoning.push(part.text);
    else if (part.type === "fileReference") files.push(part.file.path);
    else if (part.type === "unknown") unknown.push(part.kind);
    else if (part.type === "toolCall") calls.push(part.call);
    else if (part.type === "toolResult" && part.result.callId) {
      results.set(part.result.callId, { output: part.result.output, isError: part.result.isError });
    }
  }
  return { texts, reasoning, files, unknown, calls, results };
}

export function messageText(message: Message): string {
  return message.contentParts
    .filter((p): p is Extract<ContentPart, { type: "text" }> => p.type === "text")
    .map((p) => p.text)
    .join("\n\n");
}

export function truncateMiddle(value: string, max = 48): string {
  if (value.length <= max) return value;
  const keep = Math.floor((max - 1) / 2);
  return `${value.slice(0, keep)}…${value.slice(value.length - keep)}`;
}
