import { Loader2, MousePointerClick } from "lucide-react";
import { BadgePill, Callout } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import {
  InspectorBody,
  InspectorFrame,
  InspectorHeader,
  InspectorPlaceholder,
  InspectorSection,
  MonoBox,
} from "@/features/catalog/CatalogControls";
import { HarnessChip, HarnessChips } from "@/features/catalog/HarnessMatrix";
import { plural } from "@/lib/format";
import {
  HARNESS_APPS,
  HARNESS_LABEL,
  type BrokenSkillLinkView,
  type ManagedSkillView,
  type UnmanagedSkillView,
} from "@/lib/types";
import { SkillSourceList, SkillStatusBadge } from "./SkillBits";

export type SkillInspectorSelection =
  | { kind: "managed"; skill: ManagedSkillView }
  | { kind: "unmanaged"; skill: UnmanagedSkillView }
  | { kind: "broken"; link: BrokenSkillLinkView };

export function SkillsInspector({
  selection,
  onClose,
  onMigrate,
  migratingNames,
}: {
  selection: SkillInspectorSelection | null;
  onClose: () => void;
  onMigrate: (name: string) => void;
  migratingNames: Set<string>;
}) {
  if (!selection) {
    return (
      <InspectorPlaceholder
        icon={MousePointerClick}
        title="No skill selected"
        message="Select a skill to inspect its paths, content hashes, and enabled harnesses."
      />
    );
  }
  if (selection.kind === "managed") {
    return <ManagedSkillInspector skill={selection.skill} onClose={onClose} />;
  }
  if (selection.kind === "unmanaged") {
    return (
      <UnmanagedSkillInspector
        skill={selection.skill}
        onClose={onClose}
        onMigrate={onMigrate}
        migrating={migratingNames.has(selection.skill.name)}
      />
    );
  }
  return <BrokenLinkInspector link={selection.link} onClose={onClose} />;
}

function ManagedSkillInspector({ skill, onClose }: { skill: ManagedSkillView; onClose: () => void }) {
  const builtin = skill.sourceHarnesses.length === 0;
  const enabled = HARNESS_APPS.filter((harness) => skill.enabled[harness] === true);
  return (
    <InspectorFrame label="Skill details">
      <InspectorHeader
        title={skill.name}
        onClose={onClose}
        badges={
          <>
            <BadgePill tone="neutral">Version {skill.version}</BadgePill>
            {skill.required ? (
              <BadgePill tone="info">Required</BadgePill>
            ) : (
              <BadgePill tone={builtin ? "neutral" : "info"}>{builtin ? "Built-in" : "Managed"}</BadgePill>
            )}
          </>
        }
      />
      <InspectorBody>
        <InspectorSection title="Description">
          <p className="text-[12.5px] leading-relaxed text-foreground/90">
            {skill.description || "No description provided."}
          </p>
        </InspectorSection>

        <InspectorSection title="Managed path">
          <MonoBox>
            <span className="break-all selectable">{skill.managedPath}</span>
          </MonoBox>
        </InspectorSection>

        <InspectorSection
          title="Enabled harnesses"
          action={
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
              {enabled.length} of {HARNESS_APPS.length}
            </span>
          }
        >
          {enabled.length === 0 ? (
            <p className="text-[12px] text-muted-foreground">Not enabled in any harness.</p>
          ) : (
            <HarnessChips harnesses={enabled} short={false} />
          )}
        </InspectorSection>

        <InspectorSection title="Source harnesses">
          {builtin ? (
            <p className="text-[12px] leading-relaxed text-muted-foreground">
              {skill.required
                ? "Required UltraContext skill — installed automatically in every available harness by Berth."
                : "Built-in skill — registered automatically by Berth."}
            </p>
          ) : (
            <HarnessChips harnesses={skill.sourceHarnesses} short={false} />
          )}
        </InspectorSection>
      </InspectorBody>
    </InspectorFrame>
  );
}

function UnmanagedSkillInspector({
  skill,
  onClose,
  onMigrate,
  migrating,
}: {
  skill: UnmanagedSkillView;
  onClose: () => void;
  onMigrate: (name: string) => void;
  migrating: boolean;
}) {
  const disabledReason = skill.hasConflict
    ? "Resolve differing copies first"
    : migrating
      ? "Migrating…"
      : undefined;
  return (
    <InspectorFrame label="Skill details">
      <InspectorHeader
        title={skill.name}
        onClose={onClose}
        badges={
          <>
            <SkillStatusBadge hasConflict={skill.hasConflict} />
            {skill.version ? <BadgePill tone="neutral">Version {skill.version}</BadgePill> : null}
          </>
        }
      />
      <InspectorBody>
        {skill.hasConflict ? (
          <Callout tone="warning" title="Copies differ across harnesses">
            Berth will not overwrite conflicting skills. Reconcile the copies manually, then refresh the
            catalog.
          </Callout>
        ) : null}

        <InspectorSection title="Description">
          <p className="text-[12.5px] leading-relaxed text-foreground/90">
            {skill.description || "No description provided."}
          </p>
        </InspectorSection>

        <InspectorSection title="Found in harnesses">
          <HarnessChips harnesses={skill.harnesses} short={false} />
        </InspectorSection>

        <InspectorSection
          title="Source paths"
          action={
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">
              {plural(skill.sources.length, "source")}
            </span>
          }
        >
          <SkillSourceList sources={skill.sources} fullPaths />
        </InspectorSection>

        <Button
          className="w-full"
          size="sm"
          disabled={skill.hasConflict || migrating}
          title={disabledReason}
          onClick={() => onMigrate(skill.name)}
        >
          {migrating ? <Loader2 className="size-3.5 animate-spin" /> : null}
          {migrating ? "Migrating…" : "Migrate skill"}
        </Button>
      </InspectorBody>
    </InspectorFrame>
  );
}

function BrokenLinkInspector({ link, onClose }: { link: BrokenSkillLinkView; onClose: () => void }) {
  return (
    <InspectorFrame label="Broken link details">
      <InspectorHeader
        title={link.name}
        onClose={onClose}
        badges={
          <>
            <BadgePill tone="warning">Broken link</BadgePill>
            <HarnessChip harness={link.harness} short={false} />
          </>
        }
      />
      <InspectorBody>
        <Callout tone="warning" title="Dangling symlink">
          This link points to a missing folder. It was ignored during discovery and cannot be migrated.
        </Callout>

        <InspectorSection title="Link path">
          <MonoBox>
            <span className="break-all selectable">{link.linkPath}</span>
          </MonoBox>
        </InspectorSection>

        <InspectorSection title="Target path">
          <MonoBox>
            <span className="break-all selectable">{link.target ?? "Unknown target"}</span>
          </MonoBox>
        </InspectorSection>

        <p className="text-[11.5px] leading-relaxed text-muted-foreground">
          Fix or remove the symlink in the {HARNESS_LABEL[link.harness]} folder, then refresh the catalog.
        </p>
      </InspectorBody>
    </InspectorFrame>
  );
}
