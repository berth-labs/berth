import { toast } from "sonner";
import type { Message, SessionSummary } from "@/lib/types";

export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === "string") return error;
  return String(error);
}

export async function copyText(text: string, successMessage: string): Promise<boolean> {
  try {
    if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
      throw new Error("Clipboard is not available.");
    }
    await navigator.clipboard.writeText(text);
    toast.success(successMessage);
    return true;
  } catch (error) {
    toast.error("Could not copy to clipboard", { description: errorMessage(error) });
    return false;
  }
}

export function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** Pretty-prints JSON-ish values for tool inputs, metadata and copyable records. */
export function formatJson(value: unknown): string {
  if (value === undefined) return "";
  if (typeof value === "string") return value;
  try {
    const text = JSON.stringify(value, null, 2);
    return text ?? String(value);
  } catch {
    return String(value);
  }
}

/** Plain Markdown export of a session and its loaded messages. */
export function buildSessionMarkdown(session: SessionSummary, messages: Message[]): string {
  const lines: string[] = [`# ${session.title}`, ""];
  for (const message of messages) {
    lines.push(`## ${message.role}`);
    for (const part of message.contentParts) {
      switch (part.type) {
        case "text":
          if (part.text) lines.push(part.text);
          break;
        case "reasoning":
          if (part.text) lines.push("### Thinking", part.text);
          break;
        case "toolCall":
          lines.push(`- tool: ${part.call.name}`);
          break;
        case "toolResult":
          if (part.result.output) lines.push(part.result.output);
          break;
        case "fileReference":
          if (part.file.path) lines.push(part.file.path);
          break;
        case "unknown":
          lines.push(`[${part.kind}]`);
          break;
      }
    }
    lines.push("");
  }
  return `${lines.join("\n").trimEnd()}\n`;
}
