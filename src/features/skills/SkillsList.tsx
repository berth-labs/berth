import { useMemo, type ReactNode } from "react";
import { CheckCircle2, ChevronDown, ChevronRight, Hammer, Link2Off, Loader2, SearchX } from "lucide-react";
import { BadgePill, Callout, EmptyState } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { HarnessFilterSelect, SearchInput, ShownCount, TabCount } from "@/features/catalog/CatalogControls";
import {
  HARNESS_GRID_TEMPLATE,
  HarnessChip,
  HarnessMatrixCell,
  HarnessMatrixHeader,
} from "@/features/catalog/HarnessMatrix";
import { VirtualCatalogList } from "@/features/catalog/VirtualCatalogList";
import { abbreviatePath, plural } from "@/lib/format";
import {
  HARNESS_APPS,
  type BrokenSkillLinkView,
  type HarnessApp,
  type ManagedSkillView,
  type SkillCatalogView,
  type UnmanagedSkillView,
} from "@/lib/types";
import { cn } from "@/lib/utils";
import { SkillSourceList, SkillStatusBadge } from "./SkillBits";
import {
  matchesBrokenLink,
  matchesManagedSkill,
  matchesUnmanagedSkill,
  type SkillHarnessFilter,
  type SkillSelection,
  type SkillsTab,
} from "./skills-utils";

type SkillRow =
  | { kind: "managedSection"; count: number }
  | { kind: "matrixHeader" }
  | { kind: "managed"; skill: ManagedSkillView }
  | { kind: "unmanagedHeader" }
  | { kind: "unmanaged"; skill: UnmanagedSkillView }
  | { kind: "conflict"; skill: UnmanagedSkillView }
  | { kind: "brokenGroup"; harness: HarnessApp; count: number }
  | { kind: "broken"; link: BrokenSkillLinkView };

export interface SkillsListProps {
  catalog: SkillCatalogView;
  tab: SkillsTab;
  onTabChange: (tab: SkillsTab) => void;
  search: string;
  onSearchChange: (value: string) => void;
  harnessFilter: SkillHarnessFilter;
  onHarnessFilterChange: (value: SkillHarnessFilter) => void;
  selection: SkillSelection | null;
  onSelect: (selection: SkillSelection) => void;
  savingIds: Set<string>;
  onToggle: (skill: ManagedSkillView, harness: HarnessApp, enabled: boolean) => void;
  picked: Set<string>;
  onTogglePick: (name: string, checked: boolean) => void;
  onTogglePickAll: (names: string[], checked: boolean) => void;
  onMigrateOne: (name: string) => void;
  onRequestMigrateSelected: (names: string[]) => void;
  migratingNames: Set<string>;
  migrateBusy: boolean;
  expanded: Set<string>;
  onToggleExpanded: (name: string) => void;
  onClearFilters: () => void;
}

export function SkillsList({
  catalog,
  tab,
  onTabChange,
  search,
  onSearchChange,
  harnessFilter,
  onHarnessFilterChange,
  selection,
  onSelect,
  savingIds,
  onToggle,
  picked,
  onTogglePick,
  onTogglePickAll,
  onMigrateOne,
  onRequestMigrateSelected,
  migratingNames,
  migrateBusy,
  expanded,
  onToggleExpanded,
  onClearFilters,
}: SkillsListProps) {
  const filteredManaged = useMemo(
    () => catalog.managed.filter((skill) => matchesManagedSkill(skill, search, harnessFilter)),
    [catalog.managed, search, harnessFilter],
  );
  const filteredUnmanaged = useMemo(
    () => catalog.unmanaged.filter((skill) => matchesUnmanagedSkill(skill, search, harnessFilter)),
    [catalog.unmanaged, search, harnessFilter],
  );
  const filteredConflicts = useMemo(
    () => filteredUnmanaged.filter((skill) => skill.hasConflict),
    [filteredUnmanaged],
  );
  const filteredBroken = useMemo(
    () => catalog.brokenLinks.filter((link) => matchesBrokenLink(link, search, harnessFilter)),
    [catalog.brokenLinks, search, harnessFilter],
  );

  const managedTotal = catalog.managed.length;
  const unmanagedTotal = catalog.unmanaged.length;
  const conflictTotal = useMemo(
    () => catalog.unmanaged.filter((skill) => skill.hasConflict).length,
    [catalog.unmanaged],
  );
  const brokenTotal = catalog.brokenLinks.length;
  const allTotal = managedTotal + unmanagedTotal;

  const visibleUnmanagedNames = useMemo(
    () => filteredUnmanaged.map((skill) => skill.name),
    [filteredUnmanaged],
  );
  const pickedNames = useMemo(
    () => catalog.unmanaged.filter((skill) => picked.has(skill.name)).map((skill) => skill.name),
    [catalog.unmanaged, picked],
  );
  const pickedCount = pickedNames.length;

  let shownCount = 0;
  let totalForView = 0;
  if (tab === "all") {
    shownCount = filteredManaged.length + filteredUnmanaged.length;
    totalForView = allTotal;
  } else if (tab === "managed") {
    shownCount = filteredManaged.length;
    totalForView = managedTotal;
  } else if (tab === "unmanaged") {
    shownCount = filteredUnmanaged.length;
    totalForView = unmanagedTotal;
  } else if (tab === "conflicts") {
    shownCount = filteredConflicts.length;
    totalForView = conflictTotal;
  } else {
    shownCount = filteredBroken.length;
    totalForView = brokenTotal;
  }

  const rows = useMemo<SkillRow[]>(() => {
    if (tab === "managed") return filteredManaged.map((skill) => ({ kind: "managed", skill }));
    if (tab === "unmanaged") return filteredUnmanaged.map((skill) => ({ kind: "unmanaged", skill }));
    if (tab === "conflicts") return filteredConflicts.map((skill) => ({ kind: "conflict", skill }));
    if (tab === "broken") {
      const out: SkillRow[] = [];
      for (const harness of HARNESS_APPS) {
        const links = filteredBroken.filter((link) => link.harness === harness);
        if (links.length === 0) continue;
        out.push({ kind: "brokenGroup", harness, count: links.length });
        for (const link of links) out.push({ kind: "broken", link });
      }
      return out;
    }
    const out: SkillRow[] = [];
    if (filteredManaged.length > 0) {
      out.push({ kind: "managedSection", count: filteredManaged.length });
      out.push({ kind: "matrixHeader" });
      for (const skill of filteredManaged) out.push({ kind: "managed", skill });
    }
    if (filteredUnmanaged.length > 0) {
      out.push({ kind: "unmanagedHeader" });
      for (const skill of filteredUnmanaged) out.push({ kind: "unmanaged", skill });
    }
    return out;
  }, [tab, filteredManaged, filteredUnmanaged, filteredConflicts, filteredBroken]);

  const estimateSize = (row: SkillRow) => {
    switch (row.kind) {
      case "managedSection":
        return 34;
      case "matrixHeader":
        return 40;
      case "managed":
        return 52;
      case "unmanagedHeader":
        return 40;
      case "unmanaged":
        return 82;
      case "conflict":
        return 220;
      case "brokenGroup":
        return 32;
      case "broken":
        return 48;
    }
  };

  const measureRow = (row: SkillRow) => row.kind === "unmanaged" || row.kind === "conflict";

  const getKey = (row: SkillRow): string => {
    switch (row.kind) {
      case "managedSection":
        return "section:managed";
      case "matrixHeader":
        return "header:matrix";
      case "managed":
        return `managed:${row.skill.id}`;
      case "unmanagedHeader":
        return "header:unmanaged";
      case "unmanaged":
        return `unmanaged:${row.skill.name}`;
      case "conflict":
        return `conflict:${row.skill.name}`;
      case "brokenGroup":
        return `group:${row.harness}`;
      case "broken":
        return `broken:${row.link.harness}:${row.link.linkPath}`;
    }
  };

  const renderUnmanagedHeader = (names: string[], count: number) => {
    const allSelected = names.length > 0 && names.every((name) => picked.has(name));
    const someSelected = !allSelected && names.some((name) => picked.has(name));
    return (
      <UnmanagedHeader
        count={count}
        pickedCount={pickedCount}
        allSelected={allSelected}
        someSelected={someSelected}
        busy={migrateBusy}
        onToggleAll={(checked) => onTogglePickAll(names, checked)}
        onMigrateSelected={() => onRequestMigrateSelected(pickedNames)}
      />
    );
  };

  let stickyHeader: ReactNode = null;
  if (rows.length > 0) {
    if (tab === "managed") {
      stickyHeader = <HarnessMatrixHeader installed={catalog.installedHarnesses} leading="Skill" />;
    } else if (tab === "unmanaged") {
      stickyHeader = renderUnmanagedHeader(visibleUnmanagedNames, filteredUnmanaged.length);
    }
  }

  const renderRow = (row: SkillRow) => {
    switch (row.kind) {
      case "managedSection":
        return (
          <div className="flex h-[34px] items-center gap-2 border-y border-border/60 bg-muted/35 px-4">
            <span className="text-[11.5px] font-semibold text-foreground">Managed</span>
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">{row.count}</span>
          </div>
        );
      case "matrixHeader":
        return <HarnessMatrixHeader installed={catalog.installedHarnesses} leading="Skill" />;
      case "managed":
        return (
          <ManagedSkillRow
            skill={row.skill}
            selected={selection?.kind === "managed" && selection.id === row.skill.id}
            installedHarnesses={catalog.installedHarnesses}
            saving={savingIds.has(row.skill.id)}
            onSelect={() => onSelect({ kind: "managed", id: row.skill.id })}
            onToggle={onToggle}
          />
        );
      case "unmanagedHeader":
        return renderUnmanagedHeader(visibleUnmanagedNames, filteredUnmanaged.length);
      case "unmanaged":
        return (
          <UnmanagedSkillRow
            skill={row.skill}
            selected={selection?.kind === "unmanaged" && selection.name === row.skill.name}
            picked={picked.has(row.skill.name)}
            migrating={migratingNames.has(row.skill.name)}
            expanded={expanded.has(row.skill.name)}
            onSelect={() => onSelect({ kind: "unmanaged", name: row.skill.name })}
            onTogglePick={(checked) => onTogglePick(row.skill.name, checked)}
            onToggleExpanded={() => onToggleExpanded(row.skill.name)}
            onMigrate={() => onMigrateOne(row.skill.name)}
          />
        );
      case "conflict":
        return (
          <ConflictSkillRow
            skill={row.skill}
            selected={selection?.kind === "unmanaged" && selection.name === row.skill.name}
            picked={picked.has(row.skill.name)}
            onSelect={() => onSelect({ kind: "unmanaged", name: row.skill.name })}
            onTogglePick={(checked) => onTogglePick(row.skill.name, checked)}
          />
        );
      case "brokenGroup":
        return <BrokenGroupHeader harness={row.harness} count={row.count} />;
      case "broken":
        return (
          <BrokenSkillRow
            link={row.link}
            selected={
              selection?.kind === "broken" &&
              selection.harness === row.link.harness &&
              selection.linkPath === row.link.linkPath
            }
            onSelect={() =>
              onSelect({ kind: "broken", harness: row.link.harness, linkPath: row.link.linkPath })
            }
          />
        );
    }
  };

  let emptyNode: ReactNode = null;
  if (rows.length === 0) {
    const clearAction = (
      <Button variant="outline" size="sm" className="h-7 text-[12px]" onClick={onClearFilters}>
        Clear filters
      </Button>
    );
    if (tab === "managed") {
      emptyNode =
        managedTotal === 0 ? (
          <EmptyState
            icon={Hammer}
            title="No managed skills"
            message="Built-in skills and skills you migrate from harness folders appear here."
          />
        ) : (
          <EmptyState
            icon={SearchX}
            title="No managed skills match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
    } else if (tab === "unmanaged") {
      emptyNode =
        unmanagedTotal === 0 ? (
          <EmptyState
            icon={Hammer}
            title="No unmanaged skills"
            message="Skills found in harness skill folders outside Berth appear here."
          />
        ) : (
          <EmptyState
            icon={SearchX}
            title="No unmanaged skills match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
    } else if (tab === "conflicts") {
      emptyNode =
        conflictTotal === 0 ? (
          <EmptyState
            icon={CheckCircle2}
            title="No conflicting skills"
            message="Skills whose copies match across harnesses can be migrated without review."
          />
        ) : (
          <EmptyState
            icon={SearchX}
            title="No conflicts match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
    } else if (tab === "broken") {
      emptyNode =
        brokenTotal === 0 ? (
          <EmptyState
            icon={CheckCircle2}
            title="No broken links"
            message="Every skill link resolves to an existing folder."
          />
        ) : (
          <EmptyState
            icon={SearchX}
            title="No broken links match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
    } else if (allTotal === 0) {
      emptyNode = (
        <EmptyState
          icon={Hammer}
          title="No skills detected"
          message="Built-in skills and skills found in harness folders appear here."
        />
      );
    } else {
      emptyNode = (
        <EmptyState
          icon={SearchX}
          title="No skills match your filters"
          message="Try a different search term or clear the harness filter."
          action={clearAction}
        />
      );
    }
  }

  return (
    <div className="flex h-full min-h-0 flex-col bg-card/35">
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-border/70 bg-card/65 px-4 py-2.5">
        <SearchInput
          value={search}
          onChange={onSearchChange}
          placeholder="Search skills…"
          ariaLabel="Search skills"
          className="w-[170px] min-w-[140px] flex-1 sm:max-w-[230px]"
        />
        <Tabs value={tab} onValueChange={(next) => onTabChange(next as SkillsTab)} className="w-auto shrink-0">
          <TabsList className="group-data-[orientation=horizontal]/tabs:h-8 rounded-md p-0.5">
            <TabsTrigger value="all" className="px-2 text-[12px]">
              All
              <TabCount count={allTotal} />
            </TabsTrigger>
            <TabsTrigger value="managed" className="px-2 text-[12px]">
              Managed
              <TabCount count={managedTotal} />
            </TabsTrigger>
            <TabsTrigger value="unmanaged" className="px-2 text-[12px]">
              Unmanaged
              <TabCount count={unmanagedTotal} />
            </TabsTrigger>
            <TabsTrigger value="conflicts" className="px-2 text-[12px]">
              Conflicts
              <TabCount count={conflictTotal} />
            </TabsTrigger>
            <TabsTrigger value="broken" className="px-2 text-[12px]">
              Broken links
              <TabCount count={brokenTotal} />
            </TabsTrigger>
          </TabsList>
        </Tabs>
        <div className="ml-auto flex items-center gap-2.5">
          <HarnessFilterSelect value={harnessFilter} onChange={onHarnessFilterChange} />
          <ShownCount shown={shownCount} total={totalForView} />
        </div>
      </div>

      {tab === "conflicts" && conflictTotal > 0 ? (
        <div className="shrink-0 px-4 pt-3">
          <Callout tone="warning" title="Conflicting copies are never overwritten">
            Skills with different content hashes across harnesses are left untouched. Reconcile the differing
            copies in their harness folders, then refresh the catalog.
          </Callout>
        </div>
      ) : null}

      {tab === "broken" && brokenTotal > 0 ? (
        <div className="shrink-0 px-4 pt-3">
          <Callout tone="info" title="Broken skill links">
            Dangling symlinks were ignored during discovery. They point to missing folders and cannot be
            migrated.
          </Callout>
        </div>
      ) : null}

      {rows.length === 0 ? (
        <div className="min-h-0 flex-1 overflow-y-auto">{emptyNode}</div>
      ) : (
        <VirtualCatalogList
          rows={rows}
          estimateSize={estimateSize}
          renderRow={renderRow}
          getKey={getKey}
          header={stickyHeader}
          measure={measureRow}
          resetKey={`${tab}|${search}|${harnessFilter}`}
        />
      )}
    </div>
  );
}

function ManagedSkillRow({
  skill,
  selected,
  installedHarnesses,
  saving,
  onSelect,
  onToggle,
}: {
  skill: ManagedSkillView;
  selected: boolean;
  installedHarnesses: HarnessApp[];
  saving: boolean;
  onSelect: () => void;
  onToggle: (skill: ManagedSkillView, harness: HarnessApp, enabled: boolean) => void;
}) {
  const builtin = skill.sourceHarnesses.length === 0;
  const caption = `v${skill.version}${skill.description ? ` · ${skill.description}` : ""}`;
  return (
    <div
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "grid h-[52px] cursor-default items-center border-b border-border/45 px-4 transition-colors duration-100",
        selected ? "bg-accent/65 shadow-[inset_2px_0_0_var(--primary)]" : "hover:bg-muted/40",
      )}
      style={{ gridTemplateColumns: HARNESS_GRID_TEMPLATE }}
    >
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onSelect();
        }}
        className="flex min-w-0 flex-col items-start justify-center gap-0.5 pr-3 text-left outline-none focus-visible:underline focus-visible:decoration-primary/60 focus-visible:underline-offset-2"
        title={`${skill.name} — ${caption}`}
      >
        <span className="flex max-w-full min-w-0 items-center gap-1.5 overflow-hidden">
          <span className="min-w-0 truncate text-[13px] font-medium leading-[1.25] text-foreground">
            {skill.name}
          </span>
          {skill.required ? (
            <BadgePill tone="info">Required</BadgePill>
          ) : builtin ? (
            <BadgePill tone="neutral">Built-in</BadgePill>
          ) : (
            skill.sourceHarnesses.map((harness) => (
              <HarnessChip key={harness} harness={harness} short className="h-[18px] px-1 text-[10px]" />
            ))
          )}
        </span>
        <span className="flex max-w-full min-w-0 items-center gap-1 text-[11px] leading-[1.3] text-muted-foreground">
          <span className="shrink-0">v{skill.version}</span>
          {skill.description ? (
            <>
              <span className="text-muted-foreground/50">·</span>
              <span className="min-w-0 truncate" title={skill.description}>
                {skill.description}
              </span>
            </>
          ) : null}
        </span>
      </button>
      {HARNESS_APPS.map((harness) => (
        <HarnessMatrixCell
          key={harness}
          itemName={skill.name}
          harness={harness}
          checked={skill.enabled[harness] === true}
          installed={installedHarnesses.includes(harness)}
          saving={saving}
          locked={skill.required}
          onCheckedChange={(next) => onToggle(skill, harness, next)}
        />
      ))}
    </div>
  );
}

function UnmanagedSkillRow({
  skill,
  selected,
  picked,
  migrating,
  expanded,
  onSelect,
  onTogglePick,
  onToggleExpanded,
  onMigrate,
}: {
  skill: UnmanagedSkillView;
  selected: boolean;
  picked: boolean;
  migrating: boolean;
  expanded: boolean;
  onSelect: () => void;
  onTogglePick: (checked: boolean) => void;
  onToggleExpanded: () => void;
  onMigrate: () => void;
}) {
  const disabledReason = skill.hasConflict
    ? "Resolve differing copies first"
    : migrating
      ? "Migrating…"
      : undefined;
  return (
    <div
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "border-b border-border/45 transition-colors duration-100",
        selected ? "bg-accent/65 shadow-[inset_2px_0_0_var(--primary)]" : "hover:bg-muted/35",
      )}
    >
      <div className="flex items-start gap-2.5 px-4 py-2.5">
        <div className="pt-0.5" onClick={(event) => event.stopPropagation()}>
          <Checkbox
            checked={picked}
            onCheckedChange={(next) => onTogglePick(next === true)}
            aria-label={`Select ${skill.name}`}
          />
        </div>
        <div className="min-w-0 flex-1">
          <button
            type="button"
            onClick={(event) => {
              event.stopPropagation();
              onSelect();
            }}
            className="flex max-w-full min-w-0 items-center gap-1.5 text-left outline-none focus-visible:underline focus-visible:decoration-primary/60 focus-visible:underline-offset-2"
            title={skill.name}
          >
            <span className="min-w-0 truncate text-[13px] font-medium leading-[1.25] text-foreground">
              {skill.name}
            </span>
            <SkillStatusBadge hasConflict={skill.hasConflict} />
            {skill.version ? (
              <span className="shrink-0 font-mono text-[10.5px] text-muted-foreground">v{skill.version}</span>
            ) : null}
          </button>
          {skill.description ? (
            <div
              className="mt-0.5 max-w-full truncate text-[11.5px] leading-[1.35] text-muted-foreground"
              title={skill.description}
            >
              {skill.description}
            </div>
          ) : null}
          <div className="mt-1 flex min-w-0 items-center gap-2">
            <div className="flex min-w-0 flex-1 flex-nowrap items-center gap-1 overflow-hidden">
              {skill.harnesses.map((harness) => (
                <HarnessChip key={harness} harness={harness} short />
              ))}
            </div>
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                onToggleExpanded();
              }}
              aria-expanded={expanded}
              aria-label={`${expanded ? "Hide" : "Show"} source paths for ${skill.name}`}
              className="flex shrink-0 items-center gap-0.5 rounded px-1 py-0.5 text-[10.5px] font-medium text-muted-foreground hover:bg-muted hover:text-foreground"
            >
              {expanded ? <ChevronDown className="size-3" /> : <ChevronRight className="size-3" />}
              {plural(skill.sources.length, "source")}
            </button>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1" onClick={(event) => event.stopPropagation()}>
          <Button
            variant="outline"
            size="xs"
            className="h-7 px-2 text-[11.5px]"
            disabled={skill.hasConflict || migrating}
            title={disabledReason ?? `Migrate ${skill.name}`}
            aria-label={`Migrate ${skill.name}`}
            onClick={onMigrate}
          >
            {migrating ? <Loader2 className="size-3 animate-spin" /> : null}
            Migrate
          </Button>
        </div>
      </div>
      {expanded ? (
        <div className="px-4 pb-3 pl-[42px]">
          <SkillSourceList sources={skill.sources} fullPaths />
        </div>
      ) : null}
    </div>
  );
}

function ConflictSkillRow({
  skill,
  selected,
  picked,
  onSelect,
  onTogglePick,
}: {
  skill: UnmanagedSkillView;
  selected: boolean;
  picked: boolean;
  onSelect: () => void;
  onTogglePick: (checked: boolean) => void;
}) {
  return (
    <div
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "border-b border-l-2 border-border/50 border-l-amber-500/70 px-4 py-3 transition-colors duration-100",
        selected ? "bg-accent/65" : "bg-amber-500/[0.035] hover:bg-amber-500/[0.07]",
      )}
    >
      <div className="flex items-start gap-2.5">
        <div className="pt-0.5" onClick={(event) => event.stopPropagation()}>
          <Checkbox
            checked={picked}
            onCheckedChange={(next) => onTogglePick(next === true)}
            aria-label={`Select ${skill.name}`}
          />
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-1.5">
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                onSelect();
              }}
              className="max-w-full truncate text-left text-[13px] font-medium text-foreground outline-none hover:underline focus-visible:underline"
              title={skill.name}
            >
              {skill.name}
            </button>
            <SkillStatusBadge hasConflict />
            {skill.version ? (
              <span className="font-mono text-[10.5px] text-muted-foreground">v{skill.version}</span>
            ) : null}
          </div>
          {skill.description ? (
            <p className="mt-0.5 text-[11.5px] leading-[1.4] text-muted-foreground">{skill.description}</p>
          ) : null}
          <div className="mt-1 flex flex-wrap items-center gap-1">
            {skill.harnesses.map((harness) => (
              <HarnessChip key={harness} harness={harness} short />
            ))}
          </div>
          <div className="mt-2">
            <div className="mb-1 text-[10.5px] font-semibold tracking-wider text-muted-foreground/80 uppercase">
              Copies across harnesses
            </div>
            <SkillSourceList sources={skill.sources} fullPaths />
          </div>
          <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
            Reconcile the differing copies in their harness folders, then refresh the catalog. Berth never
            overwrites conflicting skills.
          </p>
        </div>
        <div className="flex shrink-0 items-center" onClick={(event) => event.stopPropagation()}>
          <Button
            variant="outline"
            size="xs"
            className="h-7 px-2 text-[11.5px]"
            disabled
            title="Resolve differing copies first"
            aria-label={`Migrate ${skill.name}`}
          >
            Migrate
          </Button>
        </div>
      </div>
    </div>
  );
}

function BrokenGroupHeader({ harness, count }: { harness: HarnessApp; count: number }) {
  return (
    <div className="flex h-8 items-center gap-2 border-y border-border/60 bg-muted/35 px-4">
      <HarnessChip harness={harness} short={false} className="border-transparent bg-transparent px-0" />
      <span className="font-mono text-[11px] font-medium tabular-nums text-muted-foreground">{count}</span>
      <span className="text-[11px] text-muted-foreground">broken {count === 1 ? "link" : "links"}</span>
    </div>
  );
}

function BrokenSkillRow({
  link,
  selected,
  onSelect,
}: {
  link: BrokenSkillLinkView;
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onSelect}
      data-selected={selected ? "true" : undefined}
      className={cn(
        "flex h-12 w-full items-center gap-2.5 border-b border-border/45 px-4 text-left transition-colors duration-100",
        selected ? "bg-accent/65 shadow-[inset_2px_0_0_var(--primary)]" : "hover:bg-muted/40",
      )}
    >
      <Link2Off className="size-3.5 shrink-0 text-amber-600/80 dark:text-amber-400/80" aria-hidden />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-[13px] font-medium leading-[1.25] text-foreground" title={link.name}>
          {link.name}
        </span>
        <span className="flex max-w-full items-center gap-1 font-mono text-[11px] leading-[1.3] text-muted-foreground">
          <span className="truncate" title={link.linkPath}>
            {abbreviatePath(link.linkPath)}
          </span>
          <span className="shrink-0 text-muted-foreground/60">→</span>
          <span className="truncate" title={link.target ?? undefined}>
            {link.target ? abbreviatePath(link.target) : "unknown target"}
          </span>
        </span>
      </span>
    </button>
  );
}

function UnmanagedHeader({
  count,
  pickedCount,
  allSelected,
  someSelected,
  busy,
  onToggleAll,
  onMigrateSelected,
}: {
  count: number;
  pickedCount: number;
  allSelected: boolean;
  someSelected: boolean;
  busy: boolean;
  onToggleAll: (checked: boolean) => void;
  onMigrateSelected: () => void;
}) {
  return (
    <div className="flex h-10 items-center gap-2.5 border-b border-border/60 bg-muted/35 px-4">
      <Checkbox
        checked={allSelected ? true : someSelected ? "indeterminate" : false}
        disabled={count === 0}
        onCheckedChange={(next) => onToggleAll(next === true)}
        aria-label="Select all unmanaged skills"
      />
      <span className="text-[11.5px] font-semibold text-foreground">Unmanaged</span>
      <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">{count}</span>
      <div className="ml-auto flex items-center gap-2">
        <span className="hidden font-mono text-[10.5px] tabular-nums text-muted-foreground sm:inline">
          {pickedCount} selected
        </span>
        <Button
          variant="outline"
          size="xs"
          className="h-6 px-2 text-[11px]"
          disabled={pickedCount === 0 || busy}
          onClick={onMigrateSelected}
        >
          Migrate selected ({pickedCount})
        </Button>
      </div>
    </div>
  );
}
