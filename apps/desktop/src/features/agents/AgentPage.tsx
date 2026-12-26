import { useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { ShellLeading } from "@/components/ui/list-header";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { IconButton } from "@/components/ui/icon-button";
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
            <Button variant="ghost" size="control" onClick={back.onClick}>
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
  onNew,
}: {
  label: ReactNode;
  agents: readonly Agent[];
  current: Agent;
  onSwitch: (agent: Agent) => void;
  onNew: () => void;
}) {
  const [open, setOpen] = useState(false);
  const picked = useRef<HTMLButtonElement>(null);
  const choose = (act: () => void) => {
    setOpen(false);
    act();
  };
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button
          variant="ghost-foreground"
          size="control"
          aria-label={`Switch Agent, now ${current.name}`}
        >
          <span className="agent-crumb-now">{label}</span>
          <DesktopIcon name="ChevronDown" size={14} data-icon="inline-end" />
        </Button>
      </DialogTrigger>
      <DialogContent
        size="sm"
        surface="centered"
        variant="flush"
        showCloseButton={false}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          picked.current?.focus();
        }}
      >
        <div className="dialog-shell-compact-header">
          <DialogTitle>Choose an Agent</DialogTitle>
          <DialogDescription className="sr-only">
            Open another Agent or make a new one.
          </DialogDescription>
        </div>
        <ul className="dialog-shell-body agent-picks">
          {agents.map((agent) => (
            <li key={agent.id}>
              <button
                type="button"
                ref={agent.id === current.id ? picked : undefined}
                aria-current={agent.id === current.id || undefined}
                onClick={() => choose(() => onSwitch(agent))}
              >
                <AgentFace agent={agent} size={28} />
                <span className="agent-pick-text">
                  <span className="agent-cut">
                    {agent.name} · @{agent.handle}
                  </span>
                  <small className="agent-cut">{agent.description}</small>
                </span>
                <DesktopIcon name="ChevronRight" size={14} />
              </button>
            </li>
          ))}
          <li>
            <button type="button" onClick={() => choose(onNew)}>
              <DesktopIcon name="Plus" />
              <span className="agent-pick-text">New Agent</span>
              <DesktopIcon name="ChevronRight" size={14} />
            </button>
          </li>
        </ul>
        <div className="dialog-shell-compact-actions">
          <DialogClose asChild>
            <IconButton label="Close" size="icon-control">
              <DesktopIcon name="X" />
            </IconButton>
          </DialogClose>
        </div>
      </DialogContent>
    </Dialog>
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
