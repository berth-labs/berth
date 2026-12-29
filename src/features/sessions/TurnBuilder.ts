import type { FileReference, Message, MessageRole, ReaderFilter, ToolCall, ToolResult } from "@/lib/types";

export interface ToolStep {
  id: string;
  call: ToolCall;
  result: ToolResult | null;
}

export interface Turn {
  id: string;
  role: MessageRole;
  timestamp: string | null;
  model: string | null;
  texts: string[];
  reasoning: string[];
  steps: ToolStep[];
  files: FileReference[];
  unknown: string[];
  metadata: Record<string, unknown>;
}

const CHANGE_TOOL_TOKENS = ["patch", "edit", "write", "file"];

export function isChangeTool(name: string): boolean {
  const lower = name.toLowerCase();
  return CHANGE_TOOL_TOKENS.some((token) => lower.includes(token));
}

/**
 * A message whose only content was a tool result attached to another message has nothing left to
 * render on its own. Metadata alone does not create a visible turn for user, assistant or tool
 * roles; only system/unknown records still surface their metadata when nothing else is present.
 */
function hasVisibleContent(turn: Turn): boolean {
  if (
    turn.texts.length > 0 ||
    turn.reasoning.length > 0 ||
    turn.steps.length > 0 ||
    turn.files.length > 0 ||
    turn.unknown.length > 0
  ) {
    return true;
  }
  if (turn.role === "system" || turn.role === "unknown") {
    return Object.keys(turn.metadata).length > 0;
  }
  return false;
}

function includeTurn(turn: Turn, filter: ReaderFilter): boolean {
  switch (filter) {
    case "all":
      return hasVisibleContent(turn);
    case "chat":
      return turn.texts.length > 0 || turn.reasoning.length > 0;
    case "changes":
      return turn.files.length > 0 || turn.steps.some((step) => isChangeTool(step.call.name));
  }
}

/**
 * Builds document-style turns from the loaded messages. Tool results are attached to their tool
 * call by call id across every loaded message; unmatched results become standalone "Tool result"
 * steps on the message that carried them.
 */
export function buildTurns(messages: Message[], filter: ReaderFilter): Turn[] {
  const resultsByCall = new Map<string, ToolResult>();
  const callIds = new Set<string>();

  for (const message of messages) {
    for (const part of message.contentParts) {
      if (part.type === "toolCall") {
        if (part.call.id) callIds.add(part.call.id);
      } else if (part.type === "toolResult") {
        if (part.result.callId) resultsByCall.set(part.result.callId, part.result);
      }
    }
  }

  const turns: Turn[] = [];
  for (const message of messages) {
    const turn = makeTurn(message, resultsByCall, callIds);
    if (includeTurn(turn, filter)) turns.push(turn);
  }
  return turns;
}

function makeTurn(message: Message, resultsByCall: Map<string, ToolResult>, callIds: Set<string>): Turn {
  const texts: string[] = [];
  const reasoning: string[] = [];
  const steps: ToolStep[] = [];
  const files: FileReference[] = [];
  const unknown: string[] = [];

  message.contentParts.forEach((part, index) => {
    switch (part.type) {
      case "text":
        if (part.text) texts.push(part.text);
        break;
      case "reasoning":
        if (part.text) reasoning.push(part.text);
        break;
      case "toolCall": {
        const result = part.call.id ? (resultsByCall.get(part.call.id) ?? null) : null;
        steps.push({
          id: part.call.id ?? `${message.id}:call:${index}`,
          call: part.call,
          result,
        });
        break;
      }
      case "toolResult": {
        // Results that belong to a tool call are attached to that call's step. Only orphan
        // results (missing or unmatched call id) become standalone steps.
        if (part.result.callId && callIds.has(part.result.callId)) break;
        steps.push({
          id: `${message.id}:result:${index}`,
          call: { id: part.result.callId, name: "Tool result", input: {}, status: null },
          result: part.result,
        });
        break;
      }
      case "fileReference":
        files.push(part.file);
        break;
      case "unknown":
        unknown.push(part.kind);
        break;
    }
  });

  return {
    id: message.id,
    role: message.role,
    timestamp: message.timestamp,
    model: message.model,
    texts,
    reasoning,
    steps,
    files,
    unknown,
    metadata: message.metadata ?? {},
  };
}
