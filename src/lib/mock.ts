import type {
  AppInfo,
  AppPreferences,
  BackupRecord,
  ContextFile,
  ContextPreview,
  HarnessApp,
  IndexHealth,
  ManagedSkillView,
  McpCatalogView,
  McpServerView,
  Message,
  MessagePage,
  MigrationOverview,
  ProjectSummary,
  SessionBundle,
  SessionListResponse,
  SessionSummary,
  SkillCatalogView,
  UnmanagedMcpView,
  UnmanagedSkillView,
} from "@/lib/types";

const now = new Date("2026-12-28T18:00:00Z");
const iso = (minutesAgo: number) => new Date(now.getTime() - minutesAgo * 60_000).toISOString();

const projects: ProjectSummary[] = [
  {
    id: "project:1111111111111111",
    agent: "claude-code",
    path: "/Users/demo/projects/shop-api",
    name: "shop-api",
    sessionCount: 4,
    subagentCount: 1,
    lastActivityAt: iso(45),
    pathIsInferred: false,
    agents: ["claude-code", "opencode"],
  },
  {
    id: "project:2222222222222222",
    agent: "claude-code",
    path: "/Users/demo/projects/web-dashboard",
    name: "web-dashboard",
    sessionCount: 3,
    subagentCount: 0,
    lastActivityAt: iso(180),
    pathIsInferred: false,
    agents: ["claude-code", "codex", "antigravity"],
  },
  {
    id: "project:3333333333333333",
    agent: "opencode",
    path: "/Users/demo/projects/billing-service",
    name: "billing-service",
    sessionCount: 1,
    subagentCount: 0,
    lastActivityAt: iso(60 * 26),
    pathIsInferred: false,
    agents: ["opencode"],
  },
];

const mainSession = (over: Partial<SessionSummary> & Pick<SessionSummary, "id" | "title" | "agent" | "projectId" | "projectPath">): SessionSummary => ({
  originalId: over.id.split(":").slice(1).join(":"),
  parentSessionId: null,
  isSubagent: false,
  subagentType: null,
  createdAt: iso(120),
  updatedAt: iso(45),
  messageCount: 4,
  toolCallCount: 1,
  model: "claude-opus-4",
  sourcePath: `/Users/demo/.claude/projects/${over.id}.jsonl`,
  metadata: {},
  searchText: "",
  ...over,
});

const sessions: SessionSummary[] = [
  mainSession({
    id: "claude-code:s1",
    title: "Add rate limiting to the checkout API",
    agent: "claude-code",
    projectId: "project:1111111111111111",
    projectPath: "/Users/demo/projects/shop-api",
    messageCount: 9,
    toolCallCount: 3,
    updatedAt: iso(45),
  }),
  mainSession({
    id: "claude-code:s1-sub",
    title: "Find every place that authenticates API keys",
    agent: "claude-code",
    projectId: "project:1111111111111111",
    projectPath: "/Users/demo/projects/shop-api",
    messageCount: 4,
    toolCallCount: 1,
    isSubagent: true,
    parentSessionId: "claude-code:s1",
    subagentType: "Explore",
    updatedAt: iso(44),
  }),
  mainSession({
    id: "claude-code:s2",
    title: "Fix N+1 query in order listing",
    agent: "claude-code",
    projectId: "project:1111111111111111",
    projectPath: "/Users/demo/projects/shop-api",
    messageCount: 8,
    toolCallCount: 2,
    updatedAt: iso(75),
  }),
  mainSession({
    id: "opencode:s3",
    title: "Move invoices to the new schema",
    agent: "opencode",
    projectId: "project:3333333333333333",
    projectPath: "/Users/demo/projects/billing-service",
    messageCount: 3,
    toolCallCount: 0,
    updatedAt: iso(60 * 26),
  }),
  mainSession({
    id: "claude-code:s4",
    title: "Revenue chart respects the date range",
    agent: "claude-code",
    projectId: "project:2222222222222222",
    projectPath: "/Users/demo/projects/web-dashboard",
    messageCount: 5,
    toolCallCount: 2,
    updatedAt: iso(180),
  }),
  mainSession({
    id: "codex:s5",
    title: "Demo Codex session",
    agent: "codex",
    projectId: "project:2222222222222222",
    projectPath: "/Users/demo/projects/web-dashboard",
    messageCount: 2,
    toolCallCount: 0,
    updatedAt: iso(200),
  }),
  mainSession({
    id: "antigravity:s6",
    title: "Demo Antigravity session",
    agent: "antigravity",
    projectId: "project:2222222222222222",
    projectPath: "/Users/demo/projects/web-dashboard",
    messageCount: 2,
    toolCallCount: 0,
    updatedAt: iso(240),
  }),
];

const messagesBySession: Record<string, Message[]> = {
  "claude-code:s1": [
    {
      id: "m1",
      sessionId: "claude-code:s1",
      ordinal: 0,
      role: "user",
      timestamp: iso(50),
      model: null,
      contentParts: [{ type: "text", text: "Add rate limiting to the checkout endpoint. Limit each API key to 60 requests per minute." }],
      metadata: {},
    },
    {
      id: "m2",
      sessionId: "claude-code:s1",
      ordinal: 1,
      role: "assistant",
      timestamp: iso(49),
      model: "claude-opus-4",
      contentParts: [
        { type: "reasoning", text: "A sliding window keyed by API key is simpler than a token bucket here." },
        {
          type: "toolCall",
          call: { id: "t1", name: "Read", input: { file_path: "/Users/demo/projects/shop-api/src/middleware/auth.ts" }, status: null },
        },
        { type: "text", text: "I'll look at the existing auth middleware first." },
      ],
      metadata: { stop_reason: "tool_use" },
    },
    {
      id: "m3",
      sessionId: "claude-code:s1",
      ordinal: 2,
      role: "user",
      timestamp: iso(48),
      model: null,
      contentParts: [
        {
          type: "toolResult",
          result: { callId: "t1", output: "export function requireApiKey(req, res, next) { ... }", isError: false },
        },
      ],
      metadata: {},
    },
    {
      id: "m4",
      sessionId: "claude-code:s1",
      ordinal: 3,
      role: "assistant",
      timestamp: iso(47),
      model: "claude-opus-4",
      contentParts: [
        {
          type: "toolCall",
          call: { id: "t2", name: "Edit", input: { file_path: "/Users/demo/projects/shop-api/src/middleware/rateLimit.ts" }, status: null },
        },
        { type: "text", text: "A sliding window keyed by API key fits here. Adding the limiter.\n\n```ts\nexport const limiter = createLimiter({ windowMs: 60_000, max: 60 });\n```" },
      ],
      metadata: {},
    },
    {
      id: "m5",
      sessionId: "claude-code:s1",
      ordinal: 4,
      role: "user",
      timestamp: iso(46),
      model: null,
      contentParts: [{ type: "text", text: "Also return Retry-After when the limit is hit." }],
      metadata: {},
    },
    {
      id: "m6",
      sessionId: "claude-code:s1",
      ordinal: 5,
      role: "assistant",
      timestamp: iso(45),
      model: "claude-opus-4",
      contentParts: [{ type: "text", text: "Done. Requests over the limit now get 429 with a Retry-After header. All 8 tests pass." }],
      metadata: {},
    },
  ],
};

const installations = [
  {
    agent: "claude-code" as const,
    rootPath: "/Users/demo/.claude",
    storePath: "/Users/demo/.claude/projects",
    status: { kind: "available" as const },
    detail: "Reading /Users/demo/.claude/projects",
    version: "2.1.0",
    schemaSummary: null,
    sessionCount: 5,
    projectCount: 2,
    locationSource: "defaultLocation" as const,
    scannedAt: iso(10),
  },
  {
    agent: "opencode" as const,
    rootPath: "/Users/demo/.local/share/opencode",
    storePath: "/Users/demo/.local/share/opencode/opencode.db",
    status: { kind: "available" as const },
    detail: "Read-only access to opencode.db",
    version: "2.1.4",
    schemaSummary: "Schema: v2 sessions, legacy sessions, v2 messages",
    sessionCount: 1,
    projectCount: 1,
    locationSource: "defaultLocation" as const,
    scannedAt: iso(10),
  },
  {
    agent: "zcode" as const,
    rootPath: "/Users/demo/.zcode",
    storePath: "/Users/demo/.zcode/cli/db/db.sqlite",
    status: { kind: "available" as const },
    detail: "Read-only access to db.sqlite",
    version: null,
    schemaSummary: null,
    sessionCount: 1,
    projectCount: 1,
    locationSource: "defaultLocation" as const,
    scannedAt: iso(10),
  },
  {
    agent: "codex" as const,
    rootPath: "/Users/demo/.codex",
    storePath: "/Users/demo/.codex",
    status: { kind: "available" as const },
    detail: "Reading /Users/demo/.codex",
    version: null,
    schemaSummary: null,
    sessionCount: 1,
    projectCount: 1,
    locationSource: "defaultLocation" as const,
    scannedAt: iso(10),
  },
  {
    agent: "antigravity" as const,
    rootPath: "/Users/demo/.gemini/antigravity",
    storePath: "/Users/demo/.gemini/antigravity/conversations",
    status: { kind: "available" as const },
    detail: "Reading Antigravity conversations",
    version: null,
    schemaSummary: null,
    sessionCount: 1,
    projectCount: 1,
    locationSource: "defaultLocation" as const,
    scannedAt: iso(10),
  },
];

const preferences: AppPreferences = {
  theme: "system",
  autoScanEnabled: true,
  scanIntervalMinutes: 5,
  backupDirectory: null,
  backupRetentionCount: 10,
  showSubagentsInExplorer: true,
  pathOverrides: {
    claudeCodeRoot: null,
    openCodeDatabase: null,
    zcodeDatabase: null,
    codexHome: null,
    antigravityConversations: null,
  },
};

const health: IndexHealth = {
  status: "healthy",
  step: "ready",
  detail: "Context Index is healthy.",
  apiHost: "127.0.0.1:18787",
  lastIngestAt: iso(30),
  sessionCounts: {},
  logExcerpt: "",
};

const harnesses: HarnessApp[] = ["claude-code", "codex", "opencode", "zcode", "antigravity", "cursor"];

const mcpCatalog: McpCatalogView = {
  installedHarnesses: harnesses,
  managed: [
    {
      id: "context-index",
      name: "context-index",
      transport: "http",
      command: null,
      url: "http://127.0.0.1:18787/mcp",
      preview: "127.0.0.1",
      enabled: { "claude-code": true, codex: true, opencode: true, zcode: true, antigravity: false, cursor: false },
      maskedConfig: '{\n  "type": "http",\n  "url": "http://127.0.0.1:18787/mcp"\n}',
      variants: [],
    },
    {
      id: "gortex",
      name: "gortex",
      transport: "stdio",
      command: "gortex mcp",
      url: null,
      preview: "gortex mcp",
      enabled: { "claude-code": true, codex: true, opencode: true, zcode: true, antigravity: true, cursor: true },
      maskedConfig: '{\n  "command": "gortex",\n  "args": ["mcp"],\n  "env": "••••"\n}',
      variants: [],
    },
  ] satisfies McpServerView[],
  unmanaged: [
    {
      name: "ultracontext",
      transport: "http",
      preview: "127.0.0.1:18787",
      command: null,
      url: "http://127.0.0.1:18787/mcp",
      harnesses: ["claude-code", "codex", "opencode", "zcode", "antigravity", "cursor"],
      scopes: harnesses.map((h) => ({ harness: h, scope: "global" as const, projectPath: null })),
      maskedConfig: '{\n  "type": "http",\n  "url": "http://127.0.0.1:18787/mcp",\n  "headers": "••••"\n}',
      hasVariants: true,
    },
    {
      name: "headroom",
      transport: "stdio",
      preview: "npx headroom mcp",
      command: "npx",
      url: null,
      harnesses: ["claude-code", "codex", "opencode"],
      scopes: ["claude-code", "codex", "opencode"].map((h) => ({ harness: h as HarnessApp, scope: "global" as const, projectPath: null })),
      maskedConfig: '{\n  "command": "npx",\n  "args": ["headroom", "mcp"]\n}',
      hasVariants: false,
    },
    {
      name: "Sanity",
      transport: "http",
      preview: "mcp.sanity.io",
      command: null,
      url: "https://mcp.sanity.io",
      harnesses: ["claude-code"],
      scopes: [{ harness: "claude-code", scope: "global", projectPath: null }],
      maskedConfig: '{\n  "type": "http",\n  "url": "https://mcp.sanity.io"\n}',
      hasVariants: false,
    },
  ] satisfies UnmanagedMcpView[],
};

const managedSkills: ManagedSkillView[] = [
  {
    id: "skill-switch",
    name: "switch",
    version: "1",
    description: "Use Berth as the harness manager for MCP servers and skills.",
    enabled: { "claude-code": true, codex: true, opencode: true, zcode: true, antigravity: true, cursor: false },
    sourceHarnesses: [],
    managedPath: "/Users/demo/.berth/skills/switch",
  },
  {
    id: "skill-context-index",
    name: "context-index",
    version: "1",
    description: "Use the Context Index MCP tools.",
    enabled: { "claude-code": true, codex: true, opencode: true, zcode: true, antigravity: true, cursor: false },
    sourceHarnesses: [],
    managedPath: "/Users/demo/.berth/skills/context-index",
  },
  {
    id: "skill-emil",
    name: "emil",
    version: "2",
    description: "UI and motion guidance.",
    enabled: { "claude-code": true, codex: true, opencode: true, zcode: false, antigravity: false, cursor: false },
    sourceHarnesses: ["claude-code", "codex", "opencode"],
    managedPath: "/Users/demo/.berth/skills/emil",
  },
];

const unmanagedSkills: UnmanagedSkillView[] = [
  {
    name: "agent-sdk-create-agent",
    description: "Create and scaffold agents with the Agent SDK.",
    version: "1",
    harnesses: ["opencode"],
    sources: [
      {
        harness: "opencode",
        path: "/Users/demo/.config/opencode/skills/agent-sdk-create-agent",
        resolvedPath: "/Users/demo/.agents/skills/agent-sdk-create-agent",
        isSymlink: true,
        valid: true,
        contentHash: "abc123",
      },
    ],
    hasConflict: false,
  },
  {
    name: "well-architected",
    description: "Architecture, security and engineering skills.",
    version: "1",
    harnesses: ["opencode", "zcode", "cursor"],
    sources: [
      {
        harness: "opencode",
        path: "/Users/demo/.config/opencode/skills/well-architected",
        resolvedPath: "/Users/demo/.agents/skills/well-architected",
        isSymlink: true,
        valid: true,
        contentHash: "def456",
      },
      {
        harness: "zcode",
        path: "/Users/demo/.zcode/skills/well-architected",
        resolvedPath: "/Users/demo/.agents/skills/well-architected",
        isSymlink: true,
        valid: true,
        contentHash: "def456",
      },
      {
        harness: "cursor",
        path: "/Users/demo/.cursor/skills/well-architected",
        resolvedPath: "/Users/demo/.agents/skills/well-architected",
        isSymlink: true,
        valid: true,
        contentHash: "def456",
      },
    ],
    hasConflict: false,
  },
  {
    name: "caveman",
    description: "A different copy in two harnesses.",
    version: "1",
    harnesses: ["claude-code", "zcode"],
    sources: [
      {
        harness: "claude-code",
        path: "/Users/demo/.claude/skills/caveman",
        resolvedPath: "/Users/demo/.claude/skills/caveman",
        isSymlink: false,
        valid: true,
        contentHash: "aaa111",
      },
      {
        harness: "zcode",
        path: "/Users/demo/.zcode/skills/caveman",
        resolvedPath: "/Users/demo/.zcode/skills/caveman",
        isSymlink: false,
        valid: true,
        contentHash: "bbb222",
      },
    ],
    hasConflict: true,
  },
  {
    name: "native-ui-pro",
    description: "Native UI review guidelines.",
    version: "1",
    harnesses: ["claude-code", "codex"],
    sources: [
      {
        harness: "claude-code",
        path: "/Users/demo/.claude/skills/native-ui-pro",
        resolvedPath: "/Users/demo/.agents/skills/native-ui-pro",
        isSymlink: true,
        valid: true,
        contentHash: "ccc333",
      },
      {
        harness: "codex",
        path: "/Users/demo/.codex/skills/native-ui-pro",
        resolvedPath: "/Users/demo/.agents/skills/native-ui-pro",
        isSymlink: true,
        valid: true,
        contentHash: "ccc333",
      },
    ],
    hasConflict: false,
  },
];

const skillCatalog: SkillCatalogView = {
  managed: managedSkills,
  unmanaged: unmanagedSkills,
  brokenLinks: Array.from({ length: 136 }, (_, i) => ({
    harness: (i % 2 === 0 ? "zcode" : "cursor") as HarnessApp,
    name: `broken-skill-${String(i + 1).padStart(3, "0")}`,
    linkPath: `${i % 2 === 0 ? "/Users/demo/.zcode" : "/Users/demo/.cursor"}/skills/broken-skill-${i + 1}`,
    target: `/Users/demo/.agents/skills/broken-skill-${i + 1}`,
  })),
  installedHarnesses: harnesses,
};

const backupRoot = "/Users/demo/Library/Application Support/Berth/Backups";

function overview(sourceAgent: SessionSummary["agent"], targetAgent: SessionSummary["agent"]): MigrationOverview {
  const jobs: MigrationOverview["jobs"] = [];
  const backups: BackupRecord[] = [];
  return {
    sourceAgent,
    targetAgent,
    sourceRoot: "/Users/demo/.claude",
    destinationPath: "/Users/demo/.local/share/opencode/opencode.db",
    destinationStatus: { kind: "available" },
    writerStatus: { isReady: true, detail: "Built-in writer native-2 · v2 tables present", writerVersion: "native-2" },
    destinationRunning: [],
    copiesAtDestination: ["s1"],
    jobs,
    backups,
    backupRoot,
  };
}

const contextFiles: ContextFile[] = [
  {
    path: "/Users/demo/.claude/CLAUDE.md",
    displayName: "CLAUDE.md",
    agent: "claude-code",
    kind: "instructions",
    projectPath: null,
    sizeBytes: 1240,
    modifiedAt: iso(600),
  },
  {
    path: "/Users/demo/projects/shop-api/AGENTS.md",
    displayName: "AGENTS.md",
    agent: "opencode",
    kind: "instructions",
    projectPath: "/Users/demo/projects/shop-api",
    sizeBytes: 860,
    modifiedAt: iso(300),
  },
  {
    path: "/Users/demo/projects/shop-api/opencode.json",
    displayName: "opencode.json",
    agent: "opencode",
    kind: "configuration",
    projectPath: "/Users/demo/projects/shop-api",
    sizeBytes: 320,
    modifiedAt: iso(500),
  },
];

const contextContents: Record<string, string> = {
  "/Users/demo/.claude/CLAUDE.md": "# Global preferences\n\n- Keep replies concise.\n- Use TypeScript strict mode.\n",
  "/Users/demo/projects/shop-api/AGENTS.md": "# shop-api\n\nRun tests with npm test before committing.\n",
  "/Users/demo/projects/shop-api/opencode.json": "{\n  \"model\": \"string (23 characters, hidden)\",\n  \"mcp\": \"object with 2 keys\"\n}\n",
};

let mockMcpManaged = [...mcpCatalog.managed];
let mockMcpUnmanaged = [...mcpCatalog.unmanaged];
let mockSkillsManaged = [...managedSkills];
let mockSkillsUnmanaged = [...unmanagedSkills];
let mockBroken = [...skillCatalog.brokenLinks];
let mockPreferences = { ...preferences };

function findSession(id: string): SessionBundle {
  const session = sessions.find((s) => s.id === id);
  if (!session) throw new Error("Session not found");
  return {
    session,
    parent: sessions.find((s) => s.id === session.parentSessionId) ?? null,
    children: sessions.filter((s) => s.parentSessionId === session.id),
    copiedToOpenCode: session.id === "claude-code:s1",
  };
}

export const mockInvoke = async <T,>(command: string, args?: Record<string, unknown>): Promise<T> => {
  const a = args ?? {};
  switch (command) {
    case "bootstrap_app":
    case "app_status":
      return {
        startup: "ready",
        message: null,
        preferences: mockPreferences,
        indexHealth: health,
        installations,
      } as T;
    case "get_preferences":
      return mockPreferences as T;
    case "save_preferences": {
      mockPreferences = a.preferences as AppPreferences;
      return mockPreferences as T;
    }
    case "list_installations":
      return installations as T;
    case "get_index_health":
      return health as T;
    case "start_context_index":
    case "stop_context_index":
    case "restart_context_index":
      return health as T;
    case "reindex_context_index":
      return undefined as T;
    case "refresh_index":
      return {
        agents: installations.map((inst) => ({
          agent: inst.agent,
          installation: inst,
          sessionCount: inst.sessionCount,
          filesScanned: 12,
          filesReused: 0,
          error: null,
        })),
        totalSessions: sessions.length,
        finishedAt: new Date().toISOString(),
      } as T;
    case "projects_list":
      return projects as T;
    case "sessions_query": {
      const q = (a.query ?? {}) as {
        agent?: string;
        projectId?: string;
        text?: string;
        includeSubagents?: boolean;
        sort?: string;
        limit?: number;
      };
      let out = [...sessions];
      if (q.agent) out = out.filter((s) => s.agent === q.agent);
      if (q.projectId) out = out.filter((s) => s.projectId === q.projectId);
      if (q.includeSubagents === false) out = out.filter((s) => !s.isSubagent);
      if (q.text) {
        const t = q.text.toLowerCase();
        out = out.filter(
          (s) => s.title.toLowerCase().includes(t) || s.projectPath.toLowerCase().includes(t) || s.searchText.toLowerCase().includes(t),
        );
      }
      if (q.sort === "title") out.sort((x, y) => x.title.localeCompare(y.title));
      else if (q.sort === "messages") out.sort((x, y) => y.messageCount - x.messageCount);
      else out.sort((x, y) => Date.parse(y.updatedAt ?? "") - Date.parse(x.updatedAt ?? ""));
      const totalMatches = out.length;
      if (q.limit) out = out.slice(0, q.limit);
      return { sessions: out, totalMatches } satisfies SessionListResponse as T;
    }
    case "session_bundle":
      return findSession(a.id as string) as T;
    case "read_session_page": {
      const all = messagesBySession[a.sessionId as string] ?? [];
      const offset = (a.offset as number) ?? 0;
      const limit = (a.limit as number) ?? 40;
      return {
        messages: all.slice(offset, offset + limit),
        nextOffset: offset + limit < all.length ? offset + limit : null,
        issues: [],
      } satisfies MessagePage as T;
    }
    case "context_files_list":
      return contextFiles as T;
    case "context_preview": {
      const path = a.path as string;
      const text = contextContents[path] ?? "";
      return { text, truncated: false, isReadable: true } satisfies ContextPreview as T;
    }
    case "context_copy":
      return {
        source: a.sourcePath,
        destination: `${a.projectPath}/${a.fileName}`,
        previousVersionBackup: null,
      } as T;
    case "pick_path":
      return null as T;
    case "reveal_path":
    case "resume_session":
      return undefined as T;
    case "migration_overview":
      return overview(a.sourceAgent as SessionSummary["agent"], a.targetAgent as SessionSummary["agent"]) as T;
    case "migration_plan": {
      const selection = a.selection as { sourceAgent: SessionSummary["agent"]; targetAgent: SessionSummary["agent"]; selectedSessionIds: string[] };
      const selected = sessions.filter((s) => selection.selectedSessionIds.includes(s.id));
      return {
        id: `plan-${Date.now()}`,
        createdAt: new Date().toISOString(),
        selection,
        sessionsToMigrate: selected.map((s) => ({
          id: s.id,
          originId: s.originalId,
          title: s.title,
          projectPath: s.projectPath,
          isSubagent: s.isSubagent,
          parentSourceId: s.parentSessionId,
          inclusionReason: "selected",
          expectedMessageCount: s.messageCount,
          expectedUserPromptCount: 1,
          expectedToolCallCount: s.toolCallCount,
          sourcePath: s.sourcePath ?? "",
        })),
        alreadyMigrated: [],
        issues: selected.length ? [] : [{ severity: "info", code: "nothing-selected", message: "Select at least one session." }],
        sourceRoot: "/Users/demo/.claude",
        destinationDatabase: "/Users/demo/.local/share/opencode/opencode.db",
        destinationSignature: "sig",
        sourceFingerprints: {},
        expected: {
          projects: 1,
          sessions: selected.length,
          messages: selected.reduce((n, s) => n + s.messageCount, 0),
          userMessages: selected.length,
          parts: selected.reduce((n, s) => n + s.messageCount, 0),
          toolCalls: selected.reduce((n, s) => n + s.toolCallCount, 0),
        },
        skipped: {},
        canExecute: selected.length > 0,
      } as T;
    }
    case "migration_execute": {
      const plan = a.plan as { selection: unknown; sessionsToMigrate: unknown[]; id: string };
      const job = {
        id: "job-1",
        createdAt: new Date().toISOString(),
        finishedAt: new Date().toISOString(),
        status: "succeeded",
        selection: plan.selection,
        planId: plan.id,
        sessionCount: plan.sessionsToMigrate.length,
        writerVersion: "native-2",
        operation: "migration",
        stdoutExcerpt: "",
        stderrExcerpt: "",
        backupId: "b1",
        summary: `${plan.sessionsToMigrate.length} session(s) written and verified.`,
      };
      return {
        job,
        mappings: [],
        validations: [
          { id: "v1", jobId: job.id, check: "database.integrity", severity: "error", passed: true, detail: "Integrity check returned ok." },
          { id: "v2", jobId: job.id, check: "sessions.present", severity: "error", passed: true, detail: "All planned sessions exist." },
        ],
        backup: {
          id: "b1",
          createdAt: new Date().toISOString(),
          originalPath: "/Users/demo/.local/share/opencode/opencode.db",
          backupPath: `${backupRoot}/backup-1.sqlite`,
          sizeBytes: 240_000,
          sha256: "abcdef0123456789abcdef",
          integrityResult: "ok",
          sessionCount: 2,
          messageCount: 10,
          jobId: job.id,
          restoredAt: null,
        },
        publishWarning: null,
      } as T;
    }
    case "migration_verify_existing":
      return [] as T;
    case "migration_job_details":
      return { validations: [], mappings: [] } as T;
    case "migration_restore":
      return {} as T;
    case "mcp_catalog":
      return {
        managed: mockMcpManaged,
        unmanaged: mockMcpUnmanaged,
        installedHarnesses: harnesses,
      } satisfies McpCatalogView as T;
    case "mcp_set_enabled": {
      mockMcpManaged = mockMcpManaged.map((s) =>
        s.id === a.serverId ? { ...s, enabled: { ...s.enabled, [a.harness as string]: a.enabled as boolean } } : s,
      );
      return { managed: mockMcpManaged, unmanaged: mockMcpUnmanaged, installedHarnesses: harnesses } satisfies McpCatalogView as T;
    }
    case "mcp_import": {
      const names = (a.names as string[] | undefined) ?? mockMcpUnmanaged.map((u) => u.name);
      const imported: string[] = [];
      for (const name of names) {
        const entry = mockMcpUnmanaged.find((u) => u.name === name);
        if (!entry) continue;
        mockMcpManaged = [
          ...mockMcpManaged,
          {
            id: `mcp-${name}`,
            name,
            transport: entry.transport,
            command: entry.command,
            url: entry.url,
            preview: entry.preview,
            enabled: Object.fromEntries(entry.harnesses.map((h) => [h, true])),
            maskedConfig: entry.maskedConfig,
            variants: [],
          },
        ];
        mockMcpUnmanaged = mockMcpUnmanaged.filter((u) => u.name !== name);
        imported.push(name);
      }
      return { imported, skipped: [], failed: [] } as T;
    }
    case "skills_catalog":
      return {
        managed: mockSkillsManaged,
        unmanaged: mockSkillsUnmanaged,
        brokenLinks: mockBroken,
        installedHarnesses: harnesses,
      } satisfies SkillCatalogView as T;
    case "skill_set_enabled": {
      mockSkillsManaged = mockSkillsManaged.map((s) =>
        s.id === a.skillId ? { ...s, enabled: { ...s.enabled, [a.harness as string]: a.enabled as boolean } } : s,
      );
      return {
        managed: mockSkillsManaged,
        unmanaged: mockSkillsUnmanaged,
        brokenLinks: mockBroken,
        installedHarnesses: harnesses,
      } satisfies SkillCatalogView as T;
    }
    case "skills_migrate_preview": {
      const selected = mockSkillsUnmanaged.filter((s) => !a.names || (a.names as string[]).includes(s.name));
      return {
        items: selected.map((s) => ({
          name: s.name,
          sources: s.sources,
          harnesses: s.harnesses,
          hasConflict: s.hasConflict,
          action: s.hasConflict ? "conflict" : "create",
          detail: s.hasConflict ? "Different copies exist across harnesses." : `Will copy from ${s.sources.length} location(s).`,
        })),
        conflicts: selected.filter((s) => s.hasConflict).map((s) => s.name),
        brokenCount: mockBroken.length,
        totalValid: selected.filter((s) => !s.hasConflict).length,
      } as T;
    }
    case "skills_migrate": {
      const selected = mockSkillsUnmanaged.filter((s) => !a.names || (a.names as string[]).includes(s.name));
      const migrated = selected.filter((s) => !s.hasConflict).map((s) => s.name);
      for (const name of migrated) {
        const entry = selected.find((s) => s.name === name)!;
        mockSkillsManaged = [
          ...mockSkillsManaged,
          {
            id: `skill-${name}`,
            name,
            version: entry.version ?? "1",
            description: entry.description,
            enabled: Object.fromEntries(entry.harnesses.map((h) => [h, true])),
            sourceHarnesses: entry.harnesses,
            managedPath: `/Users/demo/.berth/skills/${name}`,
          },
        ];
      }
      mockSkillsUnmanaged = mockSkillsUnmanaged.filter((s) => !migrated.includes(s.name));
      return {
        migrated,
        adoptedHarnesses: {},
        skippedConflicts: selected.filter((s) => s.hasConflict).map((s) => s.name),
        skippedBroken: 0,
        failed: [],
      } as T;
    }
    case "app_info":
      return {
        version: "0.1.0",
        indexDatabasePath: "/Users/demo/Library/Application Support/Berth/berth.sqlite",
        backupDirectory: backupRoot,
        defaultBackupDirectory: backupRoot,
      } satisfies AppInfo as T;
    default:
      throw new Error(`Unknown command in mock: ${command}`);
  }
};

export const mockSeed = {
  projects,
  sessions,
  installations,
  preferences,
  health,
};
