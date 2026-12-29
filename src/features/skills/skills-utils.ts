import {
  HARNESS_APPS,
  HARNESS_LABEL,
  type BrokenSkillLinkView,
  type HarnessApp,
  type ManagedSkillView,
  type SkillMigrationPreview,
  type UnmanagedSkillView,
} from "@/lib/types";

export type SkillsTab = "all" | "managed" | "unmanaged" | "conflicts" | "broken";
export type SkillHarnessFilter = HarnessApp | "all";

export type SkillSelection =
  | { kind: "managed"; id: string }
  | { kind: "unmanaged"; name: string }
  | { kind: "broken"; harness: HarnessApp; linkPath: string };

export function matchesManagedSkill(
  skill: ManagedSkillView,
  query: string,
  harness: SkillHarnessFilter,
): boolean {
  const q = query.trim().toLowerCase();
  if (q) {
    const activeHarnesses = HARNESS_APPS.filter(
      (entry) => skill.enabled[entry] === true || skill.sourceHarnesses.includes(entry),
    );
    const haystack = [
      skill.name,
      skill.version,
      skill.description ?? "",
      ...activeHarnesses.flatMap((entry) => [entry, HARNESS_LABEL[entry]]),
    ]
      .join(" ")
      .toLowerCase();
    if (!haystack.includes(q)) return false;
  }
  if (harness === "all") return true;
  return skill.enabled[harness] === true || skill.sourceHarnesses.includes(harness);
}

export function matchesUnmanagedSkill(
  skill: UnmanagedSkillView,
  query: string,
  harness: SkillHarnessFilter,
): boolean {
  const q = query.trim().toLowerCase();
  if (q) {
    const haystack = [
      skill.name,
      skill.version ?? "",
      skill.description ?? "",
      ...skill.harnesses.flatMap((entry) => [entry, HARNESS_LABEL[entry]]),
      ...skill.sources.flatMap((source) => [
        source.harness,
        HARNESS_LABEL[source.harness],
        source.path,
        source.resolvedPath ?? "",
      ]),
    ]
      .join(" ")
      .toLowerCase();
    if (!haystack.includes(q)) return false;
  }
  if (harness === "all") return true;
  return skill.harnesses.includes(harness) || skill.sources.some((source) => source.harness === harness);
}

export function matchesBrokenLink(
  link: BrokenSkillLinkView,
  query: string,
  harness: SkillHarnessFilter,
): boolean {
  if (harness !== "all" && link.harness !== harness) return false;
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [link.name, link.linkPath, link.target ?? "", link.harness, HARNESS_LABEL[link.harness]].some(
    (value) => value.toLowerCase().includes(q),
  );
}

export interface SkillPreviewStats {
  willCreate: number;
  adoptHarnesses: number;
  conflicts: number;
  brokenLinks: number;
  totalValid: number;
}

export function previewStats(preview: SkillMigrationPreview): SkillPreviewStats {
  let willCreate = 0;
  let adoptHarnesses = 0;
  let conflicts = 0;
  for (const item of preview.items) {
    if (item.action === "create") willCreate += 1;
    else if (item.action === "adopt") adoptHarnesses += new Set(item.harnesses).size;
    else if (item.action === "conflict") conflicts += 1;
  }
  return {
    willCreate,
    adoptHarnesses,
    conflicts: Math.max(preview.conflicts.length, conflicts),
    brokenLinks: preview.brokenCount,
    totalValid: preview.totalValid,
  };
}

export function brokenCountsByHarness(
  links: BrokenSkillLinkView[],
): { harness: HarnessApp; count: number }[] {
  const counts = new Map<HarnessApp, number>();
  for (const link of links) {
    counts.set(link.harness, (counts.get(link.harness) ?? 0) + 1);
  }
  return HARNESS_APPS.filter((harness) => (counts.get(harness) ?? 0) > 0).map((harness) => ({
    harness,
    count: counts.get(harness) ?? 0,
  }));
}
