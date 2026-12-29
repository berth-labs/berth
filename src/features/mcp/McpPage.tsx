import { useMemo, useState } from "react";
import { Download, RefreshCw } from "lucide-react";
import { toast } from "sonner";
import { PageToolbar } from "@/components/app/PageHeader";
import { Button } from "@/components/ui/button";
import { TooltipProvider } from "@/components/ui/tooltip";
import { CatalogErrorCallout, CatalogLoadingSkeleton } from "@/features/catalog/CatalogControls";
import { CatalogSplit } from "@/features/catalog/CatalogSplit";
import { setMany, setWith } from "@/features/catalog/catalog-utils";
import { useKeyedBusy } from "@/features/catalog/useKeyedBusy";
import { plural } from "@/lib/format";
import { useMcpCatalog, useMcpImport, useMcpSetEnabled } from "@/lib/queries";
import type { HarnessApp, McpImportResult, McpServerView } from "@/lib/types";
import { cn } from "@/lib/utils";
import { McpImportDialog } from "./McpImportDialog";
import { McpInspector, type McpInspectorSelection } from "./McpInspector";
import { McpList } from "./McpList";
import type { McpHarnessFilter, McpSelection, McpView } from "./mcp-utils";

export function McpPage() {
  const query = useMcpCatalog();
  const catalog = query.data;
  const [view, setView] = useState<McpView>("all");
  const [search, setSearch] = useState("");
  const [harnessFilter, setHarnessFilter] = useState<McpHarnessFilter>("all");
  const [selection, setSelection] = useState<McpSelection | null>(null);
  const [importPick, setImportPick] = useState<Set<string>>(() => new Set());
  const [dialogNames, setDialogNames] = useState<string[] | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const saving = useKeyedBusy();
  const setEnabled = useMcpSetEnabled();
  const importMutation = useMcpImport();

  const managedCount = catalog?.managed.length ?? 0;
  const unmanagedCount = catalog?.unmanaged.length ?? 0;
  const subtitle = catalog
    ? `${plural(managedCount, "server")} · ${unmanagedCount} unmanaged`
    : query.isError
      ? "Catalog unavailable"
      : "Loading…";

  const spinning = refreshing || (query.isFetching && !query.isLoading);

  const importingNames = useMemo(() => {
    if (!importMutation.isPending) return new Set<string>();
    if (importMutation.variables) return new Set(importMutation.variables);
    return new Set((catalog?.unmanaged ?? []).map((server) => server.name));
  }, [importMutation.isPending, importMutation.variables, catalog]);

  const dialogServers = useMemo(() => {
    if (!catalog || dialogNames === null) return [];
    const wanted = new Set(dialogNames);
    return catalog.unmanaged.filter((server) => wanted.has(server.name));
  }, [catalog, dialogNames]);

  const resolvedSelection = useMemo<McpInspectorSelection | null>(() => {
    if (!catalog || !selection) return null;
    if (selection.kind === "managed") {
      const server = catalog.managed.find((entry) => entry.id === selection.id);
      return server ? { kind: "managed", server } : null;
    }
    const server = catalog.unmanaged.find((entry) => entry.name === selection.name);
    return server ? { kind: "unmanaged", server } : null;
  }, [catalog, selection]);

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await query.refetch();
    } finally {
      setRefreshing(false);
    }
  };

  const handleToggle = (server: McpServerView, harness: HarnessApp, enabled: boolean) => {
    if (server.required) return;
    if (!saving.start(server.id)) return;
    setEnabled.mutate(
      { serverId: server.id, harness, enabled },
      { onSettled: () => saving.stop(server.id) },
    );
  };

  const handleViewChange = (next: McpView) => {
    setView(next);
    setSelection(null);
  };

  const handleClearFilters = () => {
    setSearch("");
    setHarnessFilter("all");
  };

  const requestImport = (names: string[]) => {
    if (!catalog) return;
    const available = new Set(catalog.unmanaged.map((server) => server.name));
    const filtered = names.filter((name) => available.has(name));
    if (filtered.length === 0) return;
    setImportError(null);
    setDialogNames(filtered);
  };

  const handleToggleImportPick = (name: string, checked: boolean) => {
    setImportPick((prev) => setWith(prev, name, checked));
  };

  const handleToggleImportPickAll = (names: string[], checked: boolean) => {
    setImportPick((prev) => setMany(prev, names, checked));
  };

  const handleOpenChange = (open: boolean) => {
    if (open) return;
    if (importMutation.isPending) return;
    setDialogNames(null);
    setImportError(null);
  };

  const handleConfirmImport = async (names: string[]) => {
    setImportError(null);
    try {
      const result: McpImportResult = await importMutation.mutateAsync(names);
      const counts = [
        `${result.imported.length} imported`,
        `${result.skipped.length} skipped`,
        `${result.failed.length} failed`,
      ];
      if (result.imported.length > 0) {
        toast.success("MCP import complete", {
          description:
            counts.join(" · ") +
            (result.failed.length > 0
              ? `\n${result.failed.map((failure) => `${failure.name}: ${failure.message}`).join("\n")}`
              : ""),
        });
      } else if (result.failed.length > 0) {
        toast.error("MCP import finished with errors", {
          description:
            counts.join(" · ") + `\n${result.failed.map((failure) => `${failure.name}: ${failure.message}`).join("\n")}`,
        });
      } else {
        toast.message("No servers imported", { description: counts.join(" · ") });
      }

      setImportPick((prev) => {
        const next = new Set(prev);
        for (const name of [...result.imported, ...result.skipped]) next.delete(name);
        return next;
      });
      if (selection?.kind === "unmanaged" && result.imported.includes(selection.name)) {
        setSelection(null);
      }
      setDialogNames(null);
      await query.refetch();
    } catch (error) {
      setImportError(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <TooltipProvider delayDuration={200}>
      <div className="flex h-full min-h-0 flex-col bg-background">
        <PageToolbar
          title="MCP"
          subtitle={subtitle}
          actions={
            <>
              <Button
                variant="outline"
                size="sm"
                className="h-7 px-2.5 text-[12px]"
                onClick={() => void handleRefresh()}
                disabled={spinning}
                title="Refresh MCP catalog"
              >
                <RefreshCw className={cn("size-3.5", spinning && "animate-spin")} />
                Refresh
              </Button>
              {unmanagedCount > 0 && catalog ? (
                <Button
                  size="sm"
                  className="h-7 px-2.5 text-[12px]"
                  onClick={() => requestImport(catalog.unmanaged.map((server) => server.name))}
                >
                  <Download className="size-3.5" />
                  Import all…
                </Button>
              ) : null}
            </>
          }
        />

        {query.isError && !catalog ? (
          <div className="flex min-h-0 flex-1 items-start justify-center p-6">
            <CatalogErrorCallout
              title="Couldn't load the MCP catalog"
              error={query.error}
              onRetry={() => void handleRefresh()}
              retrying={spinning}
              className="max-w-xl"
            />
          </div>
        ) : query.isLoading || !catalog ? (
          <CatalogLoadingSkeleton />
        ) : (
          <>
            {query.isError ? (
              <div className="shrink-0 border-b border-border/60 px-4 py-2">
                <CatalogErrorCallout
                  title="Couldn't refresh the MCP catalog"
                  error={query.error}
                  onRetry={() => void handleRefresh()}
                  retrying={spinning}
                />
              </div>
            ) : null}
            <CatalogSplit
              mainMin={420}
              inspector={
                <McpInspector
                  selection={resolvedSelection}
                  onClose={() => setSelection(null)}
                  onImport={(name) => requestImport([name])}
                  importingNames={importingNames}
                />
              }
            >
              <McpList
                catalog={catalog}
                view={view}
                onViewChange={handleViewChange}
                search={search}
                onSearchChange={setSearch}
                harnessFilter={harnessFilter}
                onHarnessFilterChange={setHarnessFilter}
                selection={selection}
                onSelect={setSelection}
                savingIds={saving.ids}
                onToggle={handleToggle}
                importPick={importPick}
                onToggleImportPick={handleToggleImportPick}
                onToggleImportPickAll={handleToggleImportPickAll}
                onRequestImport={requestImport}
                importingNames={importingNames}
                onClearFilters={handleClearFilters}
              />
            </CatalogSplit>
          </>
        )}

        {catalog ? (
          <McpImportDialog
            open={dialogNames !== null}
            onOpenChange={handleOpenChange}
            servers={dialogServers}
            installedHarnesses={catalog.installedHarnesses}
            pending={importMutation.isPending}
            error={importError}
            onConfirm={(names) => void handleConfirmImport(names)}
          />
        ) : null}
      </div>
    </TooltipProvider>
  );
}
