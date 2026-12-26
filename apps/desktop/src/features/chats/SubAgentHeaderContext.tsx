import { useRef, useState, type ReactNode } from "react";
import { ArrowLeft, Check, ChevronDown, GitBranch, X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { PopoverFooter } from "@/components/ui/popover-footer";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import type {
  ChatState,
  LinkedRecord,
  SubAgent,
} from "@/features/chats/client";
import { RecordChip } from "@/features/chats/LinkPicker";
import { duration, folderLabel } from "@/features/chats/model";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { SubAgentViewData } from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";
import { plural } from "@/lib/format";

function statusSummary(status: SubAgent["status"]): {
  label: string;
  icon: ReactNode;
} {
  switch (status) {
    case "running":
      return {
        label: "Running",
        icon: <Spinner size={14} aria-hidden />,
      };
    case "completed":
      return {
        label: "Done",
        icon: <Check size={14} aria-hidden />,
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
  onCloseChat,
}: {
  chat: ChatState;
  view: SubAgentViewData;
  onSelectParent: (agentId: string | null) => void;
  onStop?: () => void;
  onCloseChat?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const navigating = useRef(false);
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
  const linkedRecords: LinkedRecord[] =
    linkedTickets.length > 0
      ? linkedTickets.map((ticket) => ({
          kind: "ticket",
          id: ticket.id,
          reference: ticket.reference,
          title: ticket.title,
          status: ticket.status,
        }))
      : chat.links;

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (next) navigating.current = false;
        setOpen(next);
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="compact-caption"
          data-header-context=""
          data-subagent-level=""
          aria-label={`Sub-agent details, L${depth}`}
        >
          <GitBranch data-icon="inline-start" aria-hidden />
          <span className="tabular-nums">L{depth}</span>
          <ChevronDown size={12} aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        variant="form-footer"
        aria-label="Sub-agent details"
        onCloseAutoFocus={(event) => {
          if (navigating.current) {
            navigating.current = false;
            event.preventDefault();
          }
        }}
      >
        <div className="chat-pop">
          <div className="chat-subagent-pop-group">
            <p className="chat-subagent-pop-label">Sub-agent</p>
            <div className="chat-pop-line">
              <HarnessMark
                harness={chat.harness.id}
                {...(chat.harness.mark_id && { markId: chat.harness.mark_id })}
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
              {agent.steps_count === undefined
                ? ""
                : ` · ${plural(agent.steps_count, "step")}`}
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
                navigating.current = true;
                setOpen(false);
                onSelectParent(parent?.id ?? null);
              }}
            >
              <ArrowLeft size={14} aria-hidden />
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
              <ul className="chat-pop-linked-list">
                {linkedRecords.map((record) => (
                  <li key={`${record.kind}:${record.id}`}>
                    <RecordChip
                      record={record}
                      backLabel={`Back to ${chat.title}`}
                      chatTitle={chat.title}
                      onNavigate={() => {
                        navigating.current = true;
                        setOpen(false);
                      }}
                    />
                  </li>
                ))}
              </ul>
            </div>
          )}
          {onCloseChat && (
            <div className="chat-subagent-pop-group">
              <Button
                type="button"
                variant="ghost"
                size="popover-row"
                onClick={() => {
                  navigating.current = true;
                  setOpen(false);
                  onCloseChat();
                }}
              >
                <X aria-hidden />
                Close Chat
              </Button>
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
                Stop sub-agent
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
