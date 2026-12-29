import { describe, expect, it } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { TooltipProvider } from "@/components/ui/tooltip";
import type { AgentKind, Message } from "@/lib/types";
import { TranscriptTurn } from "../TranscriptTurn";
import { buildTurns } from "../TurnBuilder";
import { buildSessionMarkdown } from "../sessionUtils";

const messages: Message[] = [
  {
    id: "m1",
    sessionId: "s1",
    ordinal: 0,
    role: "user",
    timestamp: "2026-12-28T10:00:00Z",
    model: null,
    contentParts: [{ type: "text", text: "Please **fix** this.\n\n```ts\nconst x = 1;\n```" }],
    metadata: {},
  },
  {
    id: "m2",
    sessionId: "s1",
    ordinal: 1,
    role: "assistant",
    timestamp: "2026-12-28T10:01:00Z",
    model: "claude-opus-4",
    contentParts: [
      { type: "reasoning", text: "Think first." },
      { type: "toolCall", call: { id: "t1", name: "Edit", input: { file_path: "/tmp/a.ts" }, status: null } },
      { type: "toolResult", result: { callId: "t1", output: "ok", isError: false } },
      { type: "fileReference", file: { path: "/Users/demo/projects/shop-api/src/a.ts", kind: "modified" } },
      { type: "text", text: "All set." },
    ],
    metadata: { stop_reason: "end_turn" },
  },
];

function renderTurn(agent: AgentKind) {
  const turns = buildTurns(messages, "all");
  return render(
    <TooltipProvider>
      {turns.map((turn) => (
        <TranscriptTurn key={turn.id} turn={turn} agent={agent} />
      ))}
    </TooltipProvider>,
  );
}

describe("transcript rendering", () => {
  it("renders user and assistant turns with markdown, reasoning, tool steps and metadata", () => {
    const { container } = renderTurn("claude-code");
    expect(screen.getByText("You")).toBeInTheDocument();
    expect(screen.getByText("Claude Code")).toBeInTheDocument();
    expect(screen.getByText("Edit")).toBeInTheDocument();
    expect(screen.getByText("Done")).toBeInTheDocument();
    expect(screen.getByText("All set.")).toBeInTheDocument();
    expect(screen.getByText(/Please/)).toBeInTheDocument();
    // Markdown code fence becomes a CodeBlock with its language label and copy button.
    const code = container.querySelector("code.hljs");
    expect(code?.textContent).toContain("const");
    expect(screen.getAllByRole("button", { name: "Copy code" }).length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: "Message metadata" })).toBeInTheDocument();

    // Reasoning and tool steps start collapsed and expand on click.
    expect(screen.queryByText("Think first.")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Thinking/ }));
    expect(screen.getByText("Think first.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Edit/ }));
    expect(screen.getByText("Historical record. Cannot be run from Berth.")).toBeInTheDocument();
    expect(screen.getByText("Input")).toBeInTheDocument();
    expect(screen.getByText("Result")).toBeInTheDocument();
  });

  it("builds markdown export from loaded messages", () => {
    const markdown = buildSessionMarkdown(
      {
        id: "s1",
        agent: "claude-code",
        originalId: "s1",
        projectId: "p1",
        projectPath: "/Users/demo/projects/shop-api",
        parentSessionId: null,
        isSubagent: false,
        subagentType: null,
        title: "Fix checkout",
        createdAt: null,
        updatedAt: null,
        messageCount: 2,
        toolCallCount: 1,
        model: null,
        sourcePath: null,
        metadata: {},
        searchText: "",
      },
      messages,
    );
    expect(markdown).toContain("# Fix checkout");
    expect(markdown).toContain("## user");
    expect(markdown).toContain("## assistant");
    expect(markdown).toContain("- tool: Edit");
    expect(markdown).toContain("/Users/demo/projects/shop-api/src/a.ts");
  });
});
