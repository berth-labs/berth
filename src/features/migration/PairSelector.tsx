import { ArrowRight, Check, ChevronDown } from "lucide-react";
import { AgentLogo } from "@/components/app/AgentLogo";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { AGENT_KINDS, AGENT_LABEL, type AgentKind } from "@/lib/types";

interface AgentPickerProps {
  role: "From" | "To";
  agent: AgentKind;
  otherAgent: AgentKind;
  disabled: boolean;
  onSelect: (agent: AgentKind) => void;
}

function AgentPicker({ role, agent, otherAgent, disabled, onSelect }: AgentPickerProps) {
  const side = role === "From" ? "source" : "destination";
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          disabled={disabled}
          title={`Change the ${side} agent.`}
          aria-label={`${role} agent: ${AGENT_LABEL[agent]}`}
          className="flex h-8 items-center gap-2 rounded-md border border-border bg-background px-2 text-left shadow-xs transition-colors hover:bg-accent focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50"
        >
          <AgentLogo agent={agent} size={18} />
          <span className="flex min-w-[78px] flex-col justify-center leading-none">
            <span className="text-[9.5px] font-medium text-muted-foreground">{role}</span>
            <span className="mt-1 truncate text-[12px] font-medium text-foreground">{AGENT_LABEL[agent]}</span>
          </span>
          <ChevronDown className="ml-0.5 size-3 shrink-0 text-muted-foreground" aria-hidden />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-52">
        {AGENT_KINDS.map((option) => {
          const isCurrent = option === agent;
          const isOther = option === otherAgent;
          return (
            <DropdownMenuItem
              key={option}
              disabled={disabled}
              onSelect={() => {
                if (!isCurrent) onSelect(option);
              }}
              className="gap-2 text-[12.5px]"
            >
              <AgentLogo agent={option} size={14} />
              <span className="flex-1">{AGENT_LABEL[option]}</span>
              {isCurrent && <Check className="size-3.5 text-primary" aria-hidden />}
              {!isCurrent && isOther && <span className="text-[10.5px] text-muted-foreground">Swap</span>}
            </DropdownMenuItem>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export interface PairSelectorProps {
  sourceAgent: AgentKind;
  targetAgent: AgentKind;
  disabled: boolean;
  onSelectSource: (agent: AgentKind) => void;
  onSelectTarget: (agent: AgentKind) => void;
}

export function PairSelector({
  sourceAgent,
  targetAgent,
  disabled,
  onSelectSource,
  onSelectTarget,
}: PairSelectorProps) {
  return (
    <div className="flex items-center gap-1.5">
      <AgentPicker
        role="From"
        agent={sourceAgent}
        otherAgent={targetAgent}
        disabled={disabled}
        onSelect={onSelectSource}
      />
      <ArrowRight className="size-3 shrink-0 text-muted-foreground" aria-hidden />
      <AgentPicker
        role="To"
        agent={targetAgent}
        otherAgent={sourceAgent}
        disabled={disabled}
        onSelect={onSelectTarget}
      />
    </div>
  );
}
