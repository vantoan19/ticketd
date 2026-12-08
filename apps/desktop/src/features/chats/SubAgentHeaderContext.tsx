import { useState, type ReactNode } from "react";
import {
  ArrowLeft,
  Check,
  ChevronDown,
  GitBranch,
  LoaderCircle,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { PopoverFooter } from "@/components/ui/popover-footer";
import { Reference } from "@/components/ui/reference";
import { StatusDot } from "@/components/ui/status-dot";
import type { ChatState, SubAgent } from "@/features/chats/client";
import { duration, folderLabel } from "@/features/chats/model";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { plural } from "@/lib/format";

function statusSummary(status: SubAgent["status"]): {
  label: string;
  icon: ReactNode;
} {
  switch (status) {
    case "running":
      return {
        label: "Running",
        icon: <LoaderCircle size={12} className="chat-spin" aria-hidden />,
      };
    case "completed":
      return {
        label: "Done",
        icon: <Check size={12} aria-hidden />,
      };
    case "failed":
      return {
        label: "Failed",
        icon: <StatusDot tone="attention" size={6} />,
      };
    case "stopped":
      return { label: "Stopped", icon: null };
    case "lost":
      return { label: "Contact lost", icon: null };
  }
}

export function SubAgentHeaderContext({
  chat,
  view,
  onSelectParent,
  onStop,
}: {
  chat: ChatState;
  view: SubAgentViewData;
  onSelectParent: (agentId: string | null) => void;
  onStop?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const { agent, ancestors } = view;
  const depth = ancestors.length + 1;
  const running = agent.status === "running";
  const now = useNow(running && open);
  const elapsed =
    (running ? now : Date.parse(agent.ended_at ?? "")) -
    Date.parse(agent.started_at);
  const parent = ancestors.at(-1) ?? null;
  const parentLabel = parent ? parent.title : "Main Chat";
  const canStop = running && agent.capabilities.stop && onStop !== undefined;
  const status = statusSummary(agent.status);
  const branchName = chat.folder.branch?.name;
  const folder = folderLabel(chat.folder);
  const linkedTickets = agent.linked_tickets ?? [];
  const linkedRecords =
    linkedTickets.length > 0
      ? linkedTickets.map((ticket) => ({
          key: `ticket:${ticket.id}`,
          reference: ticket.reference,
          title: ticket.title,
          status: ticket.status,
        }))
      : chat.links.map((link) => ({
          key: `${link.kind}:${link.id}`,
          reference: link.kind === "ticket" ? link.reference : null,
          title: link.title,
          status: link.kind === "ticket" ? link.status : null,
        }));

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="compact-caption"
          data-header-context=""
          aria-label={`Sub-agent details, L${depth}`}
        >
          <GitBranch size={12} aria-hidden />
          <span className="tabular-nums">L{depth}</span>
          <ChevronDown size={12} aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        collisionPadding={8}
        variant="form-footer"
        className="w-76"
        aria-label="Sub-agent details"
      >
        <div className="chat-pop">
          <div className="chat-subagent-pop-group">
            <p className="chat-subagent-pop-label">Sub-agent</p>
            <div className="chat-pop-line">
              <HarnessMark
                harness={chat.harness.id}
                name={chat.harness.name}
                decorative
              />
              {agent.type && (
                <span className="chat-subagent-pop-role shrink-0">
                  {agent.type}
                </span>
              )}
              {agent.capabilities.model && agent.model && (
                <span className="chat-pop-truncate chat-subagent-pop-model">
                  {agent.model}
                </span>
              )}
              <span className="chat-subagent-pop-status ml-auto shrink-0">
                {status.icon}
                <span>{status.label}</span>
              </span>
            </div>
            <p className="chat-subagent-pop-meta tabular-nums">
              Depth L{depth}
              {Number.isFinite(elapsed) ? ` · ${duration(elapsed)}` : ""}
              {` · ${plural(agent.steps_count, "step")}`}
            </p>
            {(!chat.folder.missing || branchName) && (
              <p className="chat-pop-branch">
                <GitBranch aria-hidden />
                <span className="chat-pop-truncate">
                  {folder}
                  {branchName ? ` · ${branchName}` : ""}
                </span>
              </p>
            )}
          </div>
          <div
            role="group"
            aria-label="Spawned by"
            className="chat-subagent-pop-group"
          >
            <p className="chat-subagent-pop-label">Spawned by</p>
            <Button
              type="button"
              variant="ghost"
              size="popover-row"
              onClick={() => {
                setOpen(false);
                onSelectParent(parent?.id ?? null);
              }}
            >
              <ArrowLeft size={13} aria-hidden />
              <span className="truncate">{parentLabel}</span>
            </Button>
          </div>
          {linkedRecords.length > 0 && (
            <div
              role="group"
              aria-label="Linked records"
              className="chat-subagent-pop-group"
            >
              <p className="chat-subagent-pop-label">Linked records</p>
              <ul className="chat-subagent-pop-links">
                {linkedRecords.map((item) => (
                  <li key={item.key} className="chat-subagent-pop-link">
                    {item.status && (
                      <StatusIcon status={item.status} decorative />
                    )}
                    {item.reference && <Reference>{item.reference}</Reference>}
                    <span className="truncate">{item.title}</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
        <PopoverFooter
          variant="actions"
          {...(canStop && {
            leading: (
              <Button
                type="button"
                variant="ghost-destructive"
                size="compact"
                onClick={() => {
                  setOpen(false);
                  onStop();
                }}
              >
                Stop worker
              </Button>
            ),
          })}
          trailing={
            <Button
              type="button"
              variant="outline"
              size="compact"
              onClick={() => setOpen(false)}
            >
              Done
            </Button>
          }
        />
      </PopoverContent>
    </Popover>
  );
}
