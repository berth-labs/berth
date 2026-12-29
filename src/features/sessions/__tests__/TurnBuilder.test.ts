import { describe, expect, it } from "vitest";
import type { Message } from "@/lib/types";
import { buildTurns, isChangeTool } from "../TurnBuilder";

function message(over: Partial<Message> & Pick<Message, "id" | "role" | "contentParts">): Message {
  return {
    sessionId: "s1",
    ordinal: 0,
    timestamp: null,
    model: null,
    metadata: {},
    ...over,
  };
}

describe("buildTurns", () => {
  it("attaches tool results to calls across messages and omits result-only messages", () => {
    const messages: Message[] = [
      message({
        id: "m1",
        role: "assistant",
        contentParts: [
          { type: "text", text: "Looking." },
          { type: "toolCall", call: { id: "t1", name: "Read", input: { file_path: "/a.ts" }, status: null } },
        ],
      }),
      message({
        id: "m2",
        role: "user",
        contentParts: [
          { type: "toolResult", result: { callId: "t1", output: "contents", isError: false } },
        ],
      }),
      message({
        id: "m3",
        role: "assistant",
        contentParts: [
          { type: "toolCall", call: { id: "t2", name: "Edit", input: { file_path: "/a.ts" }, status: null } },
          { type: "toolResult", result: { callId: "missing", output: "orphan", isError: true } },
          { type: "text", text: "Done." },
        ],
      }),
    ];

    const all = buildTurns(messages, "all");
    expect(all.map((turn) => turn.id)).toEqual(["m1", "m3"]);
    expect(all[0]?.steps).toHaveLength(1);
    expect(all[0]?.steps[0]?.result?.output).toBe("contents");
    expect(all[0]?.steps[0]?.result?.isError).toBe(false);
    expect(all[1]?.steps).toHaveLength(2);
    expect(all[1]?.steps[1]?.call.name).toBe("Tool result");
    expect(all[1]?.steps[1]?.result?.isError).toBe(true);
    expect(all[1]?.steps[1]?.call.input).toEqual({});
  });

  it("shows metadata-only turns only for system and unknown roles", () => {
    const messages: Message[] = [
      message({ id: "u", role: "user", contentParts: [], metadata: { a: 1 } }),
      message({ id: "a", role: "assistant", contentParts: [], metadata: { a: 1 } }),
      message({ id: "t", role: "tool", contentParts: [], metadata: { a: 1 } }),
      message({ id: "s", role: "system", contentParts: [], metadata: { a: 1 } }),
      message({ id: "x", role: "unknown", contentParts: [], metadata: { a: 1 } }),
      message({ id: "empty", role: "system", contentParts: [], metadata: {} }),
    ];
    expect(buildTurns(messages, "all").map((turn) => turn.id)).toEqual(["s", "x"]);
    expect(buildTurns(messages, "chat")).toHaveLength(0);
  });

  it("filters chat and changes", () => {
    const messages: Message[] = [
      message({ id: "u1", role: "user", contentParts: [{ type: "text", text: "Hello" }] }),
      message({
        id: "r1",
        role: "assistant",
        contentParts: [{ type: "reasoning", text: "Thinking" }],
      }),
      message({
        id: "read",
        role: "assistant",
        contentParts: [
          { type: "toolCall", call: { id: "t1", name: "Read", input: {}, status: null } },
          { type: "toolResult", result: { callId: "t1", output: "x", isError: false } },
        ],
      }),
      message({
        id: "edit",
        role: "assistant",
        contentParts: [
          { type: "toolCall", call: { id: "t2", name: "apply_patch", input: {}, status: null } },
        ],
      }),
      message({
        id: "file",
        role: "assistant",
        contentParts: [{ type: "fileReference", file: { path: "/a.ts", kind: "modified" } }],
      }),
      message({
        id: "unknown",
        role: "assistant",
        contentParts: [{ type: "unknown", kind: "image", raw: {} }],
      }),
    ];

    expect(buildTurns(messages, "chat").map((turn) => turn.id)).toEqual(["u1", "r1"]);
    expect(buildTurns(messages, "changes").map((turn) => turn.id)).toEqual(["edit", "file"]);
    expect(isChangeTool("Write")).toBe(true);
    expect(isChangeTool("Read")).toBe(false);
  });

  it("keeps files, unknown kinds, reasoning and metadata", () => {
    const messages: Message[] = [
      message({
        id: "m",
        role: "assistant",
        timestamp: "2026-12-28T10:00:00Z",
        model: "claude-opus-4",
        contentParts: [
          { type: "reasoning", text: "why" },
          { type: "fileReference", file: { path: "/a.ts", kind: null } },
          { type: "unknown", kind: "image", raw: { x: 1 } },
          { type: "unknown", kind: "image", raw: { x: 2 } },
        ],
        metadata: { stop: "end" },
      }),
    ];
    const [turn] = buildTurns(messages, "all");
    expect(turn?.role).toBe("assistant");
    expect(turn?.reasoning).toEqual(["why"]);
    expect(turn?.files).toEqual([{ path: "/a.ts", kind: null }]);
    expect(turn?.unknown).toEqual(["image", "image"]);
    expect(turn?.metadata).toEqual({ stop: "end" });
    expect(turn?.model).toBe("claude-opus-4");
  });
});
