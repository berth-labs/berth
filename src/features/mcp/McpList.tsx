import { useMemo, type ReactNode } from "react";
import { CheckCircle2, Download, Loader2, Plug, SearchX } from "lucide-react";
import { BadgePill, EmptyState } from "@/components/app/StateViews";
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
import { HARNESS_APPS, type HarnessApp, type McpCatalogView, type McpServerView, type UnmanagedMcpView } from "@/lib/types";
import { cn } from "@/lib/utils";
import { ScopeBadge, TransportBadge } from "./McpBits";
import {
  matchesManagedServer,
  matchesUnmanagedServer,
  summarizeScopes,
  type McpHarnessFilter,
  type McpSelection,
  type McpView,
} from "./mcp-utils";

type McpRow =
  | { kind: "managedSection"; count: number }
  | { kind: "managedHeader" }
  | { kind: "managed"; server: McpServerView }
  | { kind: "unmanagedHeader"; names: string[] }
  | { kind: "unmanaged"; server: UnmanagedMcpView };

export interface McpListProps {
  catalog: McpCatalogView;
  view: McpView;
  onViewChange: (view: McpView) => void;
  search: string;
  onSearchChange: (value: string) => void;
  harnessFilter: McpHarnessFilter;
  onHarnessFilterChange: (value: McpHarnessFilter) => void;
  selection: McpSelection | null;
  onSelect: (selection: McpSelection) => void;
  savingIds: Set<string>;
  onToggle: (server: McpServerView, harness: HarnessApp, enabled: boolean) => void;
  importPick: Set<string>;
  onToggleImportPick: (name: string, checked: boolean) => void;
  onToggleImportPickAll: (names: string[], checked: boolean) => void;
  onRequestImport: (names: string[]) => void;
  importingNames: Set<string>;
  onClearFilters: () => void;
}

export function McpList({
  catalog,
  view,
  onViewChange,
  search,
  onSearchChange,
  harnessFilter,
  onHarnessFilterChange,
  selection,
  onSelect,
  savingIds,
  onToggle,
  importPick,
  onToggleImportPick,
  onToggleImportPickAll,
  onRequestImport,
  importingNames,
  onClearFilters,
}: McpListProps) {
  const filteredManaged = useMemo(
    () => catalog.managed.filter((server) => matchesManagedServer(server, search, harnessFilter)),
    [catalog.managed, search, harnessFilter],
  );
  const filteredUnmanaged = useMemo(
    () => catalog.unmanaged.filter((server) => matchesUnmanagedServer(server, search, harnessFilter)),
    [catalog.unmanaged, search, harnessFilter],
  );

  const managedTotal = catalog.managed.length;
  const unmanagedTotal = catalog.unmanaged.length;
  const allTotal = managedTotal + unmanagedTotal;

  const visibleUnmanagedNames = useMemo(
    () => filteredUnmanaged.map((server) => server.name),
    [filteredUnmanaged],
  );
  const pickedNames = useMemo(
    () => catalog.unmanaged.filter((server) => importPick.has(server.name)).map((server) => server.name),
    [catalog.unmanaged, importPick],
  );
  const pickedCount = pickedNames.length;

  let shownCount = 0;
  let totalForView = 0;
  if (view === "all") {
    shownCount = filteredManaged.length + filteredUnmanaged.length;
    totalForView = allTotal;
  } else if (view === "managed") {
    shownCount = filteredManaged.length;
    totalForView = managedTotal;
  } else {
    shownCount = filteredUnmanaged.length;
    totalForView = unmanagedTotal;
  }

  const rows = useMemo<McpRow[]>(() => {
    if (view === "managed") return filteredManaged.map((server) => ({ kind: "managed", server }));
    if (view === "unmanaged") return filteredUnmanaged.map((server) => ({ kind: "unmanaged", server }));
    const combined: McpRow[] = [];
    if (filteredManaged.length > 0) {
      combined.push({ kind: "managedSection", count: filteredManaged.length });
      combined.push({ kind: "managedHeader" });
      for (const server of filteredManaged) combined.push({ kind: "managed", server });
    }
    if (filteredUnmanaged.length > 0) {
      combined.push({ kind: "unmanagedHeader", names: filteredUnmanaged.map((server) => server.name) });
      for (const server of filteredUnmanaged) combined.push({ kind: "unmanaged", server });
    }
    return combined;
  }, [view, filteredManaged, filteredUnmanaged]);

  const estimateSize = (row: McpRow) => {
    switch (row.kind) {
      case "managedSection":
        return 34;
      case "managedHeader":
        return 40;
      case "managed":
        return 44;
      case "unmanagedHeader":
        return 40;
      case "unmanaged":
        return 76;
    }
  };

  const getKey = (row: McpRow): string => {
    switch (row.kind) {
      case "managedSection":
        return "section:managed";
      case "managedHeader":
        return "header:managed";
      case "managed":
        return `managed:${row.server.id}`;
      case "unmanagedHeader":
        return "header:unmanaged";
      case "unmanaged":
        return `unmanaged:${row.server.name}`;
    }
  };

  const renderUnmanagedHeader = (names: string[], count: number) => {
    const allSelected = names.length > 0 && names.every((name) => importPick.has(name));
    const someSelected = !allSelected && names.some((name) => importPick.has(name));
    return (
      <UnmanagedListHeader
        count={count}
        pickedCount={pickedCount}
        allSelected={allSelected}
        someSelected={someSelected}
        busy={importingNames.size > 0}
        onToggleAll={(checked) => onToggleImportPickAll(names, checked)}
        onImportSelected={() => onRequestImport(pickedNames)}
      />
    );
  };

  let stickyHeader: ReactNode = null;
  if (rows.length > 0) {
    if (view === "managed") {
      stickyHeader = <HarnessMatrixHeader installed={catalog.installedHarnesses} leading="Server" />;
    } else if (view === "unmanaged") {
      stickyHeader = renderUnmanagedHeader(visibleUnmanagedNames, filteredUnmanaged.length);
    }
  }

  const renderRow = (row: McpRow) => {
    switch (row.kind) {
      case "managedSection":
        return (
          <div className="flex h-[34px] items-center gap-2 border-y border-border/60 bg-muted/35 px-4">
            <span className="text-[11.5px] font-semibold text-foreground">Managed</span>
            <span className="font-mono text-[10.5px] tabular-nums text-muted-foreground">{row.count}</span>
          </div>
        );
      case "managedHeader":
        return <HarnessMatrixHeader installed={catalog.installedHarnesses} leading="Server" />;
      case "managed":
        return (
          <ManagedMcpRow
            server={row.server}
            selected={selection?.kind === "managed" && selection.id === row.server.id}
            installedHarnesses={catalog.installedHarnesses}
            saving={savingIds.has(row.server.id)}
            onSelect={() => onSelect({ kind: "managed", id: row.server.id })}
            onToggle={onToggle}
          />
        );
      case "unmanagedHeader":
        return renderUnmanagedHeader(row.names, row.names.length);
      case "unmanaged":
        return (
          <UnmanagedMcpRow
            server={row.server}
            selected={selection?.kind === "unmanaged" && selection.name === row.server.name}
            picked={importPick.has(row.server.name)}
            importing={importingNames.has(row.server.name)}
            onSelect={() => onSelect({ kind: "unmanaged", name: row.server.name })}
            onTogglePick={(checked) => onToggleImportPick(row.server.name, checked)}
            onImport={() => onRequestImport([row.server.name])}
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
    if (view === "managed") {
      if (managedTotal === 0) {
        emptyNode = (
          <EmptyState
            icon={Plug}
            title="No managed servers"
            message="Import an unmanaged server to control it across harnesses from one catalog entry."
            action={
              unmanagedTotal > 0 ? (
                <Button
                  size="sm"
                  className="h-7 text-[12px]"
                  onClick={() => onRequestImport(catalog.unmanaged.map((server) => server.name))}
                >
                  <Download className="size-3.5" />
                  Import all…
                </Button>
              ) : undefined
            }
          />
        );
      } else {
        emptyNode = (
          <EmptyState
            icon={SearchX}
            title="No managed servers match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
      }
    } else if (view === "unmanaged") {
      if (unmanagedTotal === 0) {
        emptyNode = (
          <EmptyState
            icon={CheckCircle2}
            title="All detected MCP servers are managed"
            message="Nothing is waiting to be imported. New servers found in harness configuration files will appear here."
          />
        );
      } else {
        emptyNode = (
          <EmptyState
            icon={SearchX}
            title="No unmanaged servers match your filters"
            message="Try a different search term or clear the harness filter."
            action={clearAction}
          />
        );
      }
    } else if (allTotal === 0) {
      emptyNode = (
        <EmptyState
          icon={Plug}
          title="No MCP servers detected"
          message="Servers configured in Claude Code, Codex, OpenCode, ZCode, Antigravity, or Cursor appear here for import and per-harness control."
        />
      );
    } else {
      emptyNode = (
        <EmptyState
          icon={SearchX}
          title="No servers match your filters"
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
          placeholder="Search servers…"
          ariaLabel="Search MCP servers"
          className="w-[170px] min-w-[140px] flex-1 sm:max-w-[230px]"
        />
        <Tabs value={view} onValueChange={(next) => onViewChange(next as McpView)} className="w-auto shrink-0">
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
          </TabsList>
        </Tabs>
        <div className="ml-auto flex items-center gap-2.5">
          <HarnessFilterSelect value={harnessFilter} onChange={onHarnessFilterChange} />
          <ShownCount shown={shownCount} total={totalForView} />
        </div>
      </div>

      {rows.length === 0 ? (
        <div className="min-h-0 flex-1 overflow-y-auto">{emptyNode}</div>
      ) : (
        <VirtualCatalogList
          rows={rows}
          estimateSize={estimateSize}
          renderRow={renderRow}
          getKey={getKey}
          header={stickyHeader}
          resetKey={`${view}|${search}|${harnessFilter}`}
        />
      )}
    </div>
  );
}

function ManagedMcpRow({
  server,
  selected,
  installedHarnesses,
  saving,
  onSelect,
  onToggle,
}: {
  server: McpServerView;
  selected: boolean;
  installedHarnesses: HarnessApp[];
  saving: boolean;
  onSelect: () => void;
  onToggle: (server: McpServerView, harness: HarnessApp, enabled: boolean) => void;
}) {
  const caption = `${server.transport} · ${server.preview}`;
  return (
    <div
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "grid h-11 cursor-default items-center border-b border-border/45 px-4 transition-colors duration-100",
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
        className="flex min-w-0 flex-col items-start pr-3 text-left outline-none focus-visible:underline focus-visible:decoration-primary/60 focus-visible:underline-offset-2"
        title={`${server.name} — ${caption}`}
      >
        <span className="flex max-w-full min-w-0 items-center gap-1.5 overflow-hidden">
          <span className="min-w-0 truncate text-[13px] font-medium leading-[1.25] text-foreground">
            {server.name}
          </span>
          {server.required ? <BadgePill tone="info">Required</BadgePill> : null}
        </span>
        <span className="flex max-w-full min-w-0 items-center gap-1 font-mono text-[11px] leading-[1.3] text-muted-foreground">
          <span className="shrink-0">{server.transport}</span>
          <span className="text-muted-foreground/50">·</span>
          <span className="min-w-0 truncate" title={server.preview}>
            {server.preview}
          </span>
        </span>
      </button>
      {HARNESS_APPS.map((harness) => (
        <HarnessMatrixCell
          key={harness}
          itemName={server.name}
          harness={harness}
          checked={server.enabled[harness] === true}
          installed={installedHarnesses.includes(harness)}
          saving={saving}
          locked={server.required}
          onCheckedChange={(next) => onToggle(server, harness, next)}
        />
      ))}
    </div>
  );
}

function UnmanagedMcpRow({
  server,
  selected,
  picked,
  importing,
  onSelect,
  onTogglePick,
  onImport,
}: {
  server: UnmanagedMcpView;
  selected: boolean;
  picked: boolean;
  importing: boolean;
  onSelect: () => void;
  onTogglePick: (checked: boolean) => void;
  onImport: () => void;
}) {
  const caption = `${server.transport} · ${server.preview}`;
  const scopes = summarizeScopes(server.scopes);
  return (
    <div
      data-selected={selected ? "true" : undefined}
      onClick={onSelect}
      className={cn(
        "flex h-[76px] items-start gap-2.5 border-b border-border/45 px-4 py-2 transition-colors duration-100",
        selected ? "bg-accent/65 shadow-[inset_2px_0_0_var(--primary)]" : "hover:bg-muted/40",
      )}
    >
      <div className="flex h-full items-center" onClick={(event) => event.stopPropagation()}>
        <Checkbox
          checked={picked}
          onCheckedChange={(next) => onTogglePick(next === true)}
          aria-label={`Select ${server.name}`}
        />
      </div>
      <button
        type="button"
        onClick={(event) => {
          event.stopPropagation();
          onSelect();
        }}
        className="flex min-w-0 flex-1 flex-col items-start gap-0.5 text-left outline-none focus-visible:underline focus-visible:decoration-primary/60 focus-visible:underline-offset-2"
        title={`${server.name} — ${caption}`}
      >
        <span className="flex max-w-full min-w-0 items-center gap-1.5">
          <span className="min-w-0 truncate text-[13px] font-medium leading-[1.25] text-foreground" title={server.name}>
            {server.name}
          </span>
          <TransportBadge transport={server.transport} />
          {server.hasVariants ? (
            <BadgePill tone="warning" title="Found with different configuration across harnesses">
              Config differs by harness
            </BadgePill>
          ) : null}
        </span>
        <span className="flex max-w-full min-w-0 items-center gap-1 font-mono text-[11px] leading-[1.3] text-muted-foreground">
          <span className="shrink-0">{server.transport}</span>
          <span className="text-muted-foreground/50">·</span>
          <span className="min-w-0 truncate" title={server.preview}>
            {server.preview}
          </span>
        </span>
        <span className="mt-0.5 flex max-w-full flex-nowrap items-center gap-1 overflow-hidden">
          {server.harnesses.map((harness) => (
            <HarnessChip key={harness} harness={harness} short />
          ))}
          {scopes.map((scope) => (
            <ScopeBadge key={scope.key} scope={scope} label={scope.label} title={scope.title} />
          ))}
        </span>
      </button>
      <div className="flex h-full shrink-0 items-center" onClick={(event) => event.stopPropagation()}>
        <Button
          variant="outline"
          size="xs"
          className="h-7 px-2 text-[11.5px]"
          disabled={importing}
          aria-label={`Import ${server.name}`}
          title={importing ? "Importing…" : `Import ${server.name}`}
          onClick={onImport}
        >
          {importing ? <Loader2 className="size-3 animate-spin" /> : <Download className="size-3" />}
          Import
        </Button>
      </div>
    </div>
  );
}

function UnmanagedListHeader({
  count,
  pickedCount,
  allSelected,
  someSelected,
  busy,
  onToggleAll,
  onImportSelected,
}: {
  count: number;
  pickedCount: number;
  allSelected: boolean;
  someSelected: boolean;
  busy: boolean;
  onToggleAll: (checked: boolean) => void;
  onImportSelected: () => void;
}) {
  return (
    <div className="flex h-10 items-center gap-2.5 border-b border-border/60 bg-muted/35 px-4">
      <Checkbox
        checked={allSelected ? true : someSelected ? "indeterminate" : false}
        disabled={count === 0}
        onCheckedChange={(next) => onToggleAll(next === true)}
        aria-label="Select all unmanaged servers"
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
          onClick={onImportSelected}
        >
          <Download className="size-3" />
          Import selected ({pickedCount})
        </Button>
      </div>
    </div>
  );
}
