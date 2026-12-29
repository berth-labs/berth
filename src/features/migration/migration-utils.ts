import type { Tone } from "@/components/app/StateViews";
import type {
  MigrationJobStatus,
  MigrationValidationResult,
  PlanIssue,
  PlannedSession,
  SessionGroup,
  SessionMapping,
} from "@/lib/types";

export type MigrationPhase = "idle" | "planning" | "planned" | "running" | "finished";
export type ErrorRetryKind = "preview" | "verify";
export type RunStepState = "done" | "active" | "upcoming";

export interface RunStep {
  key: string;
  title: string;
}

export const RUN_STEPS: RunStep[] = [
  { key: "backup", title: "Back up destination" },
  { key: "write", title: "Write sessions in one transaction" },
  { key: "verify", title: "Verify against destination" },
];

export function toErrorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return String(error);
}

export function statusLabel(status: MigrationJobStatus): string {
  switch (status) {
    case "backingUp":
      return "Backing up";
    case "migrating":
      return "Migrating";
    case "verifying":
      return "Verifying";
    case "succeeded":
      return "Succeeded";
    case "succeededWithWarnings":
      return "Succeeded with warnings";
    case "failed":
      return "Failed";
    case "failedVerification":
      return "Failed verification";
    case "restored":
      return "Restored from backup";
  }
}

export function statusTone(status: MigrationJobStatus): Tone {
  switch (status) {
    case "succeeded":
    case "restored":
      return "success";
    case "succeededWithWarnings":
      return "warning";
    case "failed":
    case "failedVerification":
      return "error";
    case "backingUp":
    case "migrating":
    case "verifying":
      return "info";
  }
}

export function checklistStates(status: MigrationJobStatus): RunStepState[] {
  switch (status) {
    case "backingUp":
      return ["active", "upcoming", "upcoming"];
    case "migrating":
      return ["done", "active", "upcoming"];
    case "verifying":
      return ["done", "done", "active"];
    default:
      return ["done", "done", "done"];
  }
}

export function validationSeverityLabel(severity: MigrationValidationResult["severity"]): string {
  switch (severity) {
    case "error":
      return "Error";
    case "warning":
      return "Warning";
    case "info":
      return "Info";
  }
}

export function validationSeverityTone(severity: MigrationValidationResult["severity"]): Tone {
  switch (severity) {
    case "error":
      return "error";
    case "warning":
      return "warning";
    case "info":
      return "info";
  }
}

export function mappingStatusLabel(status: SessionMapping["status"]): string {
  switch (status) {
    case "verified":
      return "Verified";
    case "unverified":
      return "Unverified";
    case "failed":
      return "Failed";
  }
}

export function mappingStatusTone(status: SessionMapping["status"]): Tone {
  switch (status) {
    case "verified":
      return "success";
    case "unverified":
      return "warning";
    case "failed":
      return "error";
  }
}

export function planIssueTitle(severity: PlanIssue["severity"]): string {
  switch (severity) {
    case "blocker":
      return "Blocked";
    case "warning":
      return "Warning";
    case "info":
      return "Note";
  }
}

export function planIssueTone(severity: PlanIssue["severity"]): Tone {
  switch (severity) {
    case "blocker":
      return "error";
    case "warning":
      return "warning";
    case "info":
      return "info";
  }
}

export function inclusionBadge(reason: PlannedSession["inclusionReason"]): string | null {
  switch (reason) {
    case "selected":
      return null;
    case "subagentOfSelected":
      return "Subagent";
    case "requiredParent":
      return "Parent required";
  }
}

export function filterSessionGroups(groups: SessionGroup[], query: string): SessionGroup[] {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return groups;
  const matches = (text: string) => text.toLocaleLowerCase().includes(needle);
  const result: SessionGroup[] = [];
  for (const group of groups) {
    if (matches(group.name) || matches(group.path)) {
      result.push(group);
      continue;
    }
    const nodes = group.nodes.flatMap((node) => {
      const parentMatches = matches(node.session.title);
      const matchingChildren = node.children.filter((child) => matches(child.title));
      if (parentMatches) return [node];
      if (matchingChildren.length === 0) return [];
      return [{ session: node.session, children: node.children }];
    });
    if (nodes.length === 0) continue;
    const sessionCount = nodes.reduce((total, node) => total + 1 + node.children.length, 0);
    result.push({ ...group, nodes, sessionCount });
  }
  return result;
}
