import type { AgentKind, HarnessApp } from "@/lib/types";
import { CLAUDE_PATH } from "@/components/app/claude-path";
import { cn } from "@/lib/utils";

export function AgentLogo({ agent, size = 16, className }: { agent: AgentKind; size?: number; className?: string }) {
  const common = { width: size, height: size, viewBox: "0 0 24 24", className: cn("shrink-0", className) };
  switch (agent) {
    case "claude-code":
      return (
        <svg {...common} aria-hidden>
          <path d={CLAUDE_PATH} fill="#D97757" />
        </svg>
      );
    case "opencode":
      return (
        <svg {...common} viewBox="0 0 24 24" aria-hidden>
          <rect x="3" y="2" width="18" height="20" rx="1" fill="none" stroke="currentColor" strokeWidth="3" />
          <rect x="7" y="9" width="10" height="9" fill="currentColor" opacity="0.28" />
        </svg>
      );
    case "zcode":
      return (
        <svg {...common} viewBox="0 0 24 24" aria-hidden>
          <rect x="3" y="3" width="18" height="18" rx="4" fill="#2F6BFF" />
          <path d="M8 8h8l-8 8h8" fill="none" stroke="#fff" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      );
    case "codex":
      return (
        <svg {...common} viewBox="0 0 24 24" aria-hidden>
          <circle cx="12" cy="12" r="9" fill="none" stroke="#10A37F" strokeWidth="3" />
          <circle cx="12" cy="12" r="4" fill="#10A37F" />
        </svg>
      );
    case "antigravity":
      return (
        <svg {...common} viewBox="0 0 24 24" aria-hidden>
          <path d="M12 3 21 20h-5.4L12 13.4 8.4 20H3L12 3Z" fill="#8A5CF6" />
        </svg>
      );
  }
}

export function HarnessLogo({ harness, size = 16, className }: { harness: HarnessApp; size?: number; className?: string }) {
  if (harness === "cursor") {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" className={cn("shrink-0", className)} aria-hidden>
        <path d="M5 3l14 8-6 2-2 6L5 3Z" fill="currentColor" />
      </svg>
    );
  }
  return <AgentLogo agent={harness as AgentKind} size={size} className={className} />;
}
