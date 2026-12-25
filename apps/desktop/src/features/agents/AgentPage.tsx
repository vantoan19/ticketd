import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { ShellLeading } from "@/components/ui/list-header";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { Agent } from "@/features/agents/client";
import { AgentFace } from "@/features/agents/AgentFace";

/** One page inside Agents: the way back, what this is, and a reading column. */
export function AgentPage({
  label,
  back,
  title,
  actions,
  aside,
  children,
}: {
  label: string;
  back: { label: string; onClick: () => void };
  title: ReactNode;
  actions?: ReactNode;
  /** A panel beside the page. */
  aside?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="agent-page-frame">
      <section className="agent-page" aria-label={label}>
        <header className="agent-bar">
          <ShellLeading navOnly />
          <span className="agent-crumb">
            <Button
              variant="ghost"
              size="control"
              aria-label={`Back to ${back.label}`}
              onClick={back.onClick}
            >
              <DesktopIcon name="ArrowLeft" data-icon="inline-start" />
              <span>{back.label}</span>
            </Button>
          </span>
          <DesktopIcon name="ChevronRight" size={14} />
          {title}
          {actions && <div className="agent-bar-actions">{actions}</div>}
        </header>
        <div className="agent-scroll q-scroll">
          <div className="agent-column">{children}</div>
        </div>
      </section>
      {aside}
    </div>
  );
}

/** The current Agent or page in the bar, and the way to another Agent. */
export function AgentSwitch({
  label,
  agents,
  current,
  onSwitch,
}: {
  label: ReactNode;
  agents: readonly Agent[];
  current: Agent;
  onSwitch: (agent: Agent) => void;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost-foreground"
          size="control"
          aria-label={`Switch Agent, now ${current.name}`}
        >
          <span className="agent-crumb-now">{label}</span>
          <DesktopIcon name="ChevronDown" size={14} data-icon="inline-end" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        {agents.map((agent) => (
          <DropdownMenuItem key={agent.id} onSelect={() => onSwitch(agent)}>
            <AgentFace agent={agent} size={20} />
            <span>{agent.name}</span>
            <span className="agent-handle">@{agent.handle}</span>
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Face, name and handle at the head of an Agent's own pages. */
export function AgentIdentity({ agent }: { agent: Agent }) {
  return (
    <div className="agent-identity">
      <AgentFace agent={agent} size={48} />
      <div>
        <h1>{agent.name}</h1>
        <span className="agent-handle">@{agent.handle}</span>
      </div>
    </div>
  );
}
