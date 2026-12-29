import {
  ArrowLeftRight,
  FileText,
  FolderKanban,
  Hammer,
  MessagesSquare,
  Plug,
  RefreshCw,
  Search,
  Settings,
  type LucideIcon,
} from "lucide-react";
import { useMemo } from "react";
import { useProjects, useRefreshIndex, useSessions } from "@/lib/queries";
import { AGENT_LABEL } from "@/lib/types";
import { ROUTES, useAppStore, type AppRoute } from "@/stores/app";
import { AgentLogo } from "@/components/app/AgentLogo";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";

const ICONS: Record<AppRoute, LucideIcon> = {
  sessions: MessagesSquare,
  projects: FolderKanban,
  migration: ArrowLeftRight,
  mcp: Plug,
  skills: Hammer,
  context: FileText,
  settings: Settings,
};

export function CommandPalette() {
  const open = useAppStore((s) => s.commandOpen);
  const setOpen = useAppStore((s) => s.setCommandOpen);
  const setRoute = useAppStore((s) => s.setRoute);
  const openSession = useAppStore((s) => s.openSession);
  const openProject = useAppStore((s) => s.openProject);
  const requestSearchFocus = useAppStore((s) => s.requestSearchFocus);
  const refresh = useRefreshIndex();
  const projects = useProjects();
  const sessions = useSessions({ limit: 100, sort: "recentActivity" });

  const sessionItems = useMemo(() => (sessions.data?.sessions ?? []).slice(0, 40), [sessions.data]);

  const run = (callback: () => void) => {
    setOpen(false);
    window.setTimeout(callback, 0);
  };

  return (
    <CommandDialog
      open={open}
      onOpenChange={setOpen}
      title="Jump to"
      description="Search screens, sessions, projects and actions."
      className="top-[16%] max-w-[560px] translate-y-0"
    >
      <CommandInput placeholder="Jump to a screen, session, project or action…" />
      <CommandList className="max-h-[420px]">
        <CommandEmpty>No matches.</CommandEmpty>
        <CommandGroup heading="Screens">
          {ROUTES.map((route) => {
            const Icon = ICONS[route.id];
            return (
              <CommandItem
                key={route.id}
                value={`screen ${route.title}`}
                onSelect={() => run(() => setRoute(route.id))}
              >
                <Icon className="size-4 text-muted-foreground" />
                <span>{route.title}</span>
                <CommandShortcut>⌘{route.shortcut}</CommandShortcut>
              </CommandItem>
            );
          })}
        </CommandGroup>
        <CommandSeparator />
        <CommandGroup heading="Actions">
          <CommandItem value="refresh index scan" onSelect={() => run(() => refresh.mutate())}>
            <RefreshCw className="size-4 text-muted-foreground" />
            <span>Refresh index</span>
            <CommandShortcut>⌘R</CommandShortcut>
          </CommandItem>
          <CommandItem
            value="find sessions search"
            onSelect={() =>
              run(() => {
                setRoute("sessions");
                requestSearchFocus();
              })
            }
          >
            <Search className="size-4 text-muted-foreground" />
            <span>Find sessions</span>
            <CommandShortcut>⌘F</CommandShortcut>
          </CommandItem>
        </CommandGroup>
        {sessionItems.length > 0 && (
          <>
            <CommandSeparator />
            <CommandGroup heading="Sessions">
              {sessionItems.map((session) => (
                <CommandItem
                  key={session.id}
                  value={`session ${session.title} ${AGENT_LABEL[session.agent]} ${session.projectPath}`}
                  onSelect={() => run(() => openSession(session.id))}
                >
                  <AgentLogo agent={session.agent} size={14} />
                  <span className="truncate">{session.title}</span>
                  <span className="ml-auto max-w-[140px] truncate text-[11px] text-muted-foreground">
                    {AGENT_LABEL[session.agent]}
                  </span>
                </CommandItem>
              ))}
            </CommandGroup>
          </>
        )}
        {(projects.data?.length ?? 0) > 0 && (
          <>
            <CommandSeparator />
            <CommandGroup heading="Projects">
              {projects.data!.map((project) => (
                <CommandItem
                  key={project.id}
                  value={`project ${project.name} ${project.path}`}
                  onSelect={() => run(() => openProject(project.id))}
                >
                  <FolderKanban className="size-4 text-muted-foreground" />
                  <span className="truncate">{project.name}</span>
                  <span className="ml-auto max-w-[220px] truncate font-mono text-[11px] text-muted-foreground">
                    {project.path}
                  </span>
                </CommandItem>
              ))}
            </CommandGroup>
          </>
        )}
      </CommandList>
    </CommandDialog>
  );
}
