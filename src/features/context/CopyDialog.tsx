import { useEffect, useMemo, useState, type FormEvent } from "react";
import { Callout, InlineSpinner, PathText } from "@/components/app/StateViews";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { api } from "@/lib/api";
import { abbreviatePath } from "@/lib/format";
import { useProjects } from "@/lib/queries";
import type { ContextCopyResult, ContextFile } from "@/lib/types";

type FileName = "AGENTS.md" | "CLAUDE.md";

function isFileName(value: string): value is FileName {
  return value === "AGENTS.md" || value === "CLAUDE.md";
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function CopyDialog({
  open,
  source,
  onOpenChange,
  onCopied,
  onFailed,
}: {
  open: boolean;
  source: ContextFile | null;
  onOpenChange: (open: boolean) => void;
  onCopied: (result: ContextCopyResult) => void;
  onFailed: (message: string) => void;
}) {
  const projectsQuery = useProjects();
  const projects = useMemo(() => projectsQuery.data ?? [], [projectsQuery.data]);

  const [projectId, setProjectId] = useState<string | null>(() => projects[0]?.id ?? null);
  const [fileName, setFileName] = useState<FileName>(() =>
    source?.displayName === "CLAUDE.md" ? "CLAUDE.md" : "AGENTS.md",
  );
  const [overwrite, setOverwrite] = useState(false);
  const [conflict, setConflict] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [working, setWorking] = useState(false);

  useEffect(() => {
    if (!open) return;
    setProjectId(projects[0]?.id ?? null);
    setFileName(source?.displayName === "CLAUDE.md" ? "CLAUDE.md" : "AGENTS.md");
    setOverwrite(false);
    setConflict(null);
    setError(null);
    setWorking(false);
    // Reset only when the dialog opens or the source file changes.
  }, [open, source?.path, source?.displayName]);

  useEffect(() => {
    if (!open) return;
    if (projects.length === 0) {
      if (projectId !== null) setProjectId(null);
      return;
    }
    if (!projectId || !projects.some((project) => project.id === projectId)) {
      setProjectId(projects[0].id);
    }
  }, [open, projects, projectId]);

  if (!source) return null;

  const selectedProject = projects.find((project) => project.id === projectId) ?? null;
  const destination = selectedProject
    ? `${selectedProject.path.replace(/\/+$/, "")}/${fileName}`
    : null;
  const canSubmit = Boolean(selectedProject) && !working && (conflict === null || overwrite);

  const handleOpenChange = (next: boolean) => {
    if (working && !next) return;
    onOpenChange(next);
  };

  const handleProjectChange = (value: string) => {
    setProjectId(value);
    setConflict(null);
    setError(null);
    setOverwrite(false);
  };

  const handleFileNameChange = (value: string) => {
    if (!isFileName(value)) return;
    setFileName(value);
    setConflict(null);
    setError(null);
    setOverwrite(false);
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!selectedProject || working) return;
    if (conflict !== null && !overwrite) return;
    setWorking(true);
    setError(null);
    try {
      const result = await api.contextCopy(source.path, selectedProject.path, fileName, overwrite);
      onCopied(result);
    } catch (caught) {
      const message = errorMessage(caught);
      if (message.toLowerCase().includes("already exists")) {
        setConflict(message);
        setError(null);
        setOverwrite(false);
      } else {
        setError(message);
        onFailed(message);
      }
    } finally {
      setWorking(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="gap-4 p-5 sm:max-w-[560px]">
        <DialogHeader className="gap-1.5">
          <DialogTitle className="text-[16px] leading-tight font-semibold tracking-[-0.01em]">
            Copy {source.displayName}
          </DialogTitle>
          <DialogDescription className="text-[12.5px] leading-relaxed text-muted-foreground">
            Copies this file into a project. The source is unchanged; nothing is merged.
          </DialogDescription>
        </DialogHeader>

        <form className="space-y-4" onSubmit={(event) => void handleSubmit(event)}>
          <div className="space-y-1.5">
            <Label htmlFor="copy-dialog-project" className="text-[12px] font-medium text-foreground">
              Project
            </Label>
            <Select
              value={projectId ?? ""}
              onValueChange={handleProjectChange}
              disabled={working || projectsQuery.isLoading || projects.length === 0}
            >
              <SelectTrigger
                id="copy-dialog-project"
                className="h-8 w-full text-[12.5px]"
                aria-label="Project"
              >
                <SelectValue
                  placeholder={
                    projectsQuery.isLoading
                      ? "Loading projects…"
                      : projects.length === 0
                        ? "No projects available"
                        : "Select a project"
                  }
                >
                  {selectedProject?.name}
                </SelectValue>
              </SelectTrigger>
              <SelectContent>
                {projects.map((project) => (
                  <SelectItem key={project.id} value={project.id} className="text-[12.5px]">
                    <span className="flex min-w-0 items-center gap-2">
                      <span className="truncate font-medium">{project.name}</span>
                      <span className="truncate font-mono text-[11px] text-muted-foreground">
                        {abbreviatePath(project.path)}
                      </span>
                    </span>
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            {!projectsQuery.isLoading && projects.length === 0 && (
              <p className="text-[11.5px] text-muted-foreground">
                No projects are indexed yet. Refresh the index before copying a file.
              </p>
            )}
          </div>

          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span id="copy-dialog-filename-label" className="text-[12px] font-medium text-foreground">
                File name
              </span>
              <ToggleGroup
                type="single"
                value={fileName}
                onValueChange={handleFileNameChange}
                variant="outline"
                size="sm"
                disabled={working}
                aria-labelledby="copy-dialog-filename-label"
              >
                <ToggleGroupItem value="AGENTS.md" className="px-3 text-[12px]">
                  AGENTS.md
                </ToggleGroupItem>
                <ToggleGroupItem value="CLAUDE.md" className="px-3 text-[12px]">
                  CLAUDE.md
                </ToggleGroupItem>
              </ToggleGroup>
            </div>
          </div>

          <div className="rounded-md border border-border/80 bg-card px-3 py-2.5">
            <div className="text-[11px] font-medium text-muted-foreground">Destination</div>
            {destination ? (
              <PathText path={destination} className="mt-1 text-[12px] text-foreground" selectable />
            ) : (
              <div className="mt-1 text-[12px] text-muted-foreground">
                Choose a project to see the destination.
              </div>
            )}
          </div>

          <div className="flex items-start gap-2.5">
            <Checkbox
              id="copy-dialog-overwrite"
              checked={overwrite}
              onCheckedChange={(checked) => setOverwrite(checked === true)}
              disabled={working}
              className="mt-0.5"
            />
            <div className="min-w-0 space-y-0.5">
              <Label
                htmlFor="copy-dialog-overwrite"
                className="text-[12.5px] leading-snug font-medium text-foreground"
              >
                Replace existing file and keep a backup
              </Label>
              <p className="text-[11.5px] leading-relaxed text-muted-foreground">
                If the destination exists, the current file is kept as a timestamped backup first.
              </p>
            </div>
          </div>

          {conflict && (
            <Callout tone="warning" title="File already exists">
              <span className="break-words selectable">{conflict}</span>
              <div className="mt-0.5">
                Turn on “Replace existing file and keep a backup” to overwrite it.
              </div>
            </Callout>
          )}

          {error && (
            <Callout tone="error" title="Copy failed">
              <span className="break-words selectable">{error}</span>
            </Callout>
          )}

          <DialogFooter className="mt-1 gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => handleOpenChange(false)}
              disabled={working}
            >
              Cancel
            </Button>
            <Button type="submit" size="sm" disabled={!canSubmit} aria-busy={working || undefined}>
              {working && <InlineSpinner className="size-3.5" />}
              Copy
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
