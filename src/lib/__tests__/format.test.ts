import { describe, expect, it } from "vitest";
import { groupByProject, groupByTime, plural, resumeCommand, shellQuote, abbreviatePath, dateRangeLabel } from "@/lib/format";
import type { SessionSummary } from "@/lib/types";

const session = (over: Partial<SessionSummary> & Pick<SessionSummary, "id" | "title" | "updatedAt">): SessionSummary => ({
  agent: "claude-code",
  originalId: over.id.split(":")[1] ?? over.id,
  projectId: "p1",
  projectPath: "/Users/demo/proj",
  parentSessionId: null,
  isSubagent: false,
  subagentType: null,
  createdAt: null,
  messageCount: 1,
  toolCallCount: 0,
  model: null,
  sourcePath: null,
  metadata: {},
  searchText: "",
  ...over,
});

describe("format helpers", () => {
  it("pluralizes", () => {
    expect(plural(1, "session")).toBe("1 session");
    expect(plural(2, "session")).toBe("2 sessions");
  });

  it("quotes resume ids", () => {
    expect(shellQuote("a'b")).toBe("'a'\\''b'");
    expect(resumeCommand("claude-code", "abc")).toBe("claude --resume 'abc'");
    expect(resumeCommand("zcode", "abc")).toBeNull();
  });

  it("abbreviates home paths", () => {
    expect(abbreviatePath("/Users/mac/projects/x")).toBe("~/projects/x");
  });

  it("formats date ranges", () => {
    expect(dateRangeLabel(null, null)).toBeNull();
    const same = dateRangeLabel("2026-12-28T10:00:00Z", "2026-12-28T10:30:00Z");
    expect(same).toContain("–");
  });

  it("groups by project and sorts by latest activity", () => {
    const sessions = [
      session({ id: "claude-code:a", title: "A", updatedAt: "2026-12-28T10:00:00Z" }),
      session({ id: "claude-code:b", title: "B", projectId: "p2", projectPath: "/work/b", updatedAt: "2026-12-29T10:00:00Z" }),
      session({ id: "claude-code:child", title: "Child", parentSessionId: "claude-code:a", isSubagent: true, updatedAt: "2026-12-28T11:00:00Z" }),
    ];
    const groups = groupByProject(sessions, [{ id: "p1", name: "proj", path: "/Users/demo/proj", pathIsInferred: false }], { showSubagents: true });
    expect(groups.map((g) => g.id)).toEqual(["p2", "p1"]);
    expect(groups[1].nodes[0].children.map((s) => s.id)).toEqual(["claude-code:child"]);
    expect(groups[1].sessionCount).toBe(2);
  });

  it("groups by time chronologically", () => {
    const sessions = [
      session({ id: "claude-code:dec9", title: "Dec 9", updatedAt: "2026-12-09T10:00:00Z" }),
      session({ id: "claude-code:dec28", title: "Dec 28", updatedAt: "2026-12-28T10:00:00Z" }),
      session({ id: "claude-code:jan", title: "Jan", updatedAt: "2027-01-15T10:00:00Z" }),
    ];
    const groups = groupByTime(sessions, { showSubagents: false });
    expect(groups.map((g) => g.id)).toEqual(["day-2027-01-15", "day-2026-12-28", "day-2026-12-09"]);
  });
});
