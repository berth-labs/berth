import { Brain, FileText, ListChecks, Settings, SlidersHorizontal, type LucideIcon } from "lucide-react";
import type { ContextFile, ContextKind } from "@/lib/types";

export const CONTEXT_KIND_LABEL: Record<ContextKind, string> = {
  instructions: "Instructions",
  memory: "Memory",
  rule: "Rule",
  settings: "Settings",
  configuration: "Configuration",
};

export const CONTEXT_KIND_ICON: Record<ContextKind, LucideIcon> = {
  instructions: FileText,
  memory: Brain,
  rule: ListChecks,
  settings: Settings,
  configuration: SlidersHorizontal,
};

export function isCopyableInstruction(file: Pick<ContextFile, "kind" | "displayName">): boolean {
  return (
    file.kind === "instructions" &&
    (file.displayName === "CLAUDE.md" || file.displayName === "AGENTS.md")
  );
}

export function normalizeSearchText(value: string): string {
  return value.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
}
