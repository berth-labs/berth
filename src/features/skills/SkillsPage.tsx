import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { ArrowLeftRight, RefreshCw } from "lucide-react";
import { toast } from "sonner";
import { PageToolbar } from "@/components/app/PageHeader";
import { Button } from "@/components/ui/button";
import { TooltipProvider } from "@/components/ui/tooltip";
import { CatalogErrorCallout, CatalogLoadingSkeleton } from "@/features/catalog/CatalogControls";
import { CatalogSplit } from "@/features/catalog/CatalogSplit";
import { errorMessage, setMany, setWith } from "@/features/catalog/catalog-utils";
import { useKeyedBusy } from "@/features/catalog/useKeyedBusy";
import { api } from "@/lib/api";
import { plural } from "@/lib/format";
import { useSkillSetEnabled, useSkillsCatalog, useSkillsMigrate } from "@/lib/queries";
import type { HarnessApp, ManagedSkillView, SkillMigrationResult } from "@/lib/types";
import { cn } from "@/lib/utils";
import { SkillMigrateDialog } from "./SkillMigrateDialog";
import { SkillsInspector, type SkillInspectorSelection } from "./SkillsInspector";
import { SkillsList } from "./SkillsList";
import type { SkillHarnessFilter, SkillSelection, SkillsTab } from "./skills-utils";

interface PreviewRequest {
  names?: string[];
}

export function SkillsPage() {
  const query = useSkillsCatalog();
  const catalog = query.data;
  const [tab, setTab] = useState<SkillsTab>("all");
  const [search, setSearch] = useState("");
  const [harnessFilter, setHarnessFilter] = useState<SkillHarnessFilter>("all");
  const [selection, setSelection] = useState<SkillSelection | null>(null);
  const [picked, setPicked] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [previewRequest, setPreviewRequest] = useState<PreviewRequest | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const saving = useKeyedBusy();
  const migrating = useKeyedBusy();
  const setEnabled = useSkillSetEnabled();
  const migrateMutation = useSkillsMigrate();

  const previewKey = useMemo(
    () =>
      previewRequest?.names
        ? (["skills-migrate-preview", "selected", ...previewRequest.names] as const)
        : (["skills-migrate-preview", "all"] as const),
    [previewRequest],
  );

  const previewQuery = useQuery({
    queryKey: previewKey,
    queryFn: () => {
      const names = previewRequest?.names;
      return names && names.length > 0 ? api.skillsMigratePreview(names) : api.skillsMigratePreview();
    },
    enabled: previewRequest !== null,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });

  const managedCount = catalog?.managed.length ?? 0;
  const unmanagedCount = catalog?.unmanaged.length ?? 0;
  const brokenCount = catalog?.brokenLinks.length ?? 0;
  const subtitle = catalog
    ? `${managedCount} managed · ${unmanagedCount} unmanaged · ${plural(brokenCount, "broken link")}`
    : query.isError
      ? "Catalog unavailable"
      : "Loading…";

  const spinning = refreshing || (query.isFetching && !query.isLoading);
  const validUnmanaged = useMemo(
    () => (catalog ? catalog.unmanaged.filter((skill) => !skill.hasConflict).length : 0),
    [catalog],
  );

  const migratingNames = useMemo(() => {
    const next = new Set(migrating.ids);
    if (migrateMutation.isPending) {
      const variables = migrateMutation.variables;
      if (variables) {
        for (const name of variables) next.add(name);
      } else if (catalog) {
        for (const skill of catalog.unmanaged) {
          if (!skill.hasConflict) next.add(skill.name);
        }
      }
    }
    return next;
  }, [migrating.ids, migrateMutation.isPending, migrateMutation.variables, catalog]);

  const resolvedSelection = useMemo<SkillInspectorSelection | null>(() => {
    if (!catalog || !selection) return null;
    if (selection.kind === "managed") {
      const skill = catalog.managed.find((entry) => entry.id === selection.id);
      return skill ? { kind: "managed", skill } : null;
    }
    if (selection.kind === "unmanaged") {
      const skill = catalog.unmanaged.find((entry) => entry.name === selection.name);
      return skill ? { kind: "unmanaged", skill } : null;
    }
    const link = catalog.brokenLinks.find(
      (entry) => entry.harness === selection.harness && entry.linkPath === selection.linkPath,
    );
    return link ? { kind: "broken", link } : null;
  }, [catalog, selection]);

  const previewLoading =
    previewRequest !== null &&
    (previewQuery.isLoading ||
      previewQuery.isFetching ||
      (!previewQuery.data && !previewQuery.isError));
  const previewError =
    previewRequest !== null && previewQuery.isError && !previewQuery.isFetching
      ? errorMessage(previewQuery.error)
      : null;

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await query.refetch();
    } finally {
      setRefreshing(false);
    }
  };

  const handleToggle = (skill: ManagedSkillView, harness: HarnessApp, enabled: boolean) => {
    if (skill.required) return;
    if (!saving.start(skill.id)) return;
    setEnabled.mutate(
      { skillId: skill.id, harness, enabled },
      { onSettled: () => saving.stop(skill.id) },
    );
  };

  const handleTabChange = (next: SkillsTab) => {
    setTab(next);
    setSelection(null);
  };

  const handleClearFilters = () => {
    setSearch("");
    setHarnessFilter("all");
  };

  const handleTogglePick = (name: string, checked: boolean) => {
    setPicked((prev) => setWith(prev, name, checked));
  };

  const handleTogglePickAll = (names: string[], checked: boolean) => {
    setPicked((prev) => setMany(prev, names, checked));
  };

  const handleToggleExpanded = (name: string) => {
    setExpanded((prev) => setWith(prev, name, !prev.has(name)));
  };

  const finishMigration = async (result: SkillMigrationResult) => {
    const settled = new Set([...result.migrated, ...result.skippedConflicts]);
    setPicked((prev) => {
      const next = new Set(prev);
      for (const name of prev) {
        if (settled.has(name)) next.delete(name);
      }
      return next;
    });
    setSelection((prev) =>
      prev?.kind === "unmanaged" && result.migrated.includes(prev.name) ? null : prev,
    );

    const adopted = Object.values(result.adoptedHarnesses).reduce(
      (sum, harnesses) => sum + harnesses.length,
      0,
    );
    if (result.migrated.length === 0 && result.failed.length === 0) {
      const details: string[] = [];
      if (result.skippedConflicts.length > 0) {
        details.push(`${plural(result.skippedConflicts.length, "conflict")} skipped`);
      }
      if (result.skippedBroken > 0) {
        details.push(`${plural(result.skippedBroken, "broken link")} skipped`);
      }
      toast.message("No skills migrated", {
        description: details.length > 0 ? details.join(" · ") : undefined,
      });
    } else if (adopted > 0) {
      toast.info(`Adopted ${adopted} existing ${adopted === 1 ? "copy" : "copies"}`, {
        description: `${plural(result.migrated.length, "skill")} now managed in ~/.berth/skills.`,
      });
    }
    await query.refetch();
  };

  const handleMigrateOne = async (name: string) => {
    if (!migrating.start(name)) return;
    try {
      const result = await migrateMutation.mutateAsync([name]);
      await finishMigration(result);
    } catch {
      // useSkillsMigrate surfaces failures through a toast.
    } finally {
      migrating.stop(name);
    }
  };

  const handleRequestMigrateSelected = (names: string[]) => {
    if (names.length === 0) return;
    setPreviewRequest({ names });
  };

  const handlePreviewConfirm = async () => {
    if (!previewRequest) return;
    const names = previewRequest.names;
    try {
      const result = await migrateMutation.mutateAsync(names);
      setPreviewRequest(null);
      await finishMigration(result);
    } catch {
      // Keep the dialog open so the user can retry after reading the toast.
    }
  };

  return (
    <TooltipProvider delayDuration={200}>
      <div className="flex h-full min-h-0 flex-col bg-background">
        <PageToolbar
          title="Skills"
          subtitle={subtitle}
          actions={
            <>
              <Button
                variant="outline"
                size="sm"
                className="h-7 px-2.5 text-[12px]"
                onClick={() => void handleRefresh()}
                disabled={spinning}
                title="Refresh skills catalog"
              >
                <RefreshCw className={cn("size-3.5", spinning && "animate-spin")} />
                Refresh
              </Button>
              {validUnmanaged > 0 && catalog ? (
                <Button
                  size="sm"
                  className="h-7 px-2.5 text-[12px]"
                  onClick={() => setPreviewRequest({})}
                  disabled={migrateMutation.isPending || migrating.ids.size > 0}
                >
                  <ArrowLeftRight className="size-3.5" />
                  Migrate all…
                </Button>
              ) : null}
            </>
          }
        />

        {query.isError && !catalog ? (
          <div className="flex min-h-0 flex-1 items-start justify-center p-6">
            <CatalogErrorCallout
              title="Couldn't load the skills catalog"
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
                  title="Couldn't refresh the skills catalog"
                  error={query.error}
                  onRetry={() => void handleRefresh()}
                  retrying={spinning}
                />
              </div>
            ) : null}
            <CatalogSplit
              mainMin={480}
              inspector={
                <SkillsInspector
                  selection={resolvedSelection}
                  onClose={() => setSelection(null)}
                  onMigrate={(name) => void handleMigrateOne(name)}
                  migratingNames={migratingNames}
                />
              }
            >
              <SkillsList
                catalog={catalog}
                tab={tab}
                onTabChange={handleTabChange}
                search={search}
                onSearchChange={setSearch}
                harnessFilter={harnessFilter}
                onHarnessFilterChange={setHarnessFilter}
                selection={selection}
                onSelect={setSelection}
                savingIds={saving.ids}
                onToggle={handleToggle}
                picked={picked}
                onTogglePick={handleTogglePick}
                onTogglePickAll={handleTogglePickAll}
                onMigrateOne={(name) => void handleMigrateOne(name)}
                onRequestMigrateSelected={handleRequestMigrateSelected}
                migratingNames={migratingNames}
                migrateBusy={migrateMutation.isPending || migrating.ids.size > 0}
                expanded={expanded}
                onToggleExpanded={handleToggleExpanded}
                onClearFilters={handleClearFilters}
              />
            </CatalogSplit>
          </>
        )}

        <SkillMigrateDialog
          open={previewRequest !== null}
          onOpenChange={(open) => {
            if (!open && !migrateMutation.isPending) setPreviewRequest(null);
          }}
          loading={previewLoading}
          retrying={previewQuery.isFetching}
          error={previewError}
          onRetry={() => void previewQuery.refetch()}
          preview={previewLoading || previewError ? null : (previewQuery.data ?? null)}
          pending={migrateMutation.isPending}
          onConfirm={() => void handlePreviewConfirm()}
        />
      </div>
    </TooltipProvider>
  );
}
