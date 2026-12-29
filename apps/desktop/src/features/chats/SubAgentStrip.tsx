import { useState, type RefObject } from "react";
import {
  Bot,
  Check,
  ChevronRight,
  ChevronUp,
  CirclePause,
  Square,
  Unplug,
  X,
} from "@/lib/icons";
import {
  CompactPopover,
  CompactPopoverContent,
  CompactPopoverGroup,
  CompactPopoverRow,
  CompactPopoverTrigger,
} from "@/components/ui/compact-popover";
import {
  useCompactPopoverFocus,
  type CompactPopoverFocus,
} from "@/components/ui/use-compact-popover-focus";
import { Count } from "@/components/ui/count";
import { Disclosure } from "@/components/ui/disclosure";
import { CrossfadeText } from "@/components/ui/motion";
import { Spinner } from "@/components/ui/spinner";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import type { SubAgent } from "@/features/chats/client";
import {
  duration,
  REQUEST_WAIT,
  subAgentSecondLine,
} from "@/features/chats/model";
import {
  runningTree,
  stripWords,
  STRIP_OPENER,
} from "@/features/chats/sub-agents";
import { useNow } from "@/features/chats/use-now";

const FINISHED_ICON = {
  completed: Check,
  failed: X,
  stopped: CirclePause,
  lost: Unplug,
} as const;

const FINISHED_LABEL = {
  completed: "Completed",
  failed: "Failed",
  stopped: "Stopped",
  lost: "Contact lost",
} as const;

function clock(agent: SubAgent, now: number) {
  const end =
    agent.status === "running" ? now : Date.parse(agent.ended_at ?? "");
  const elapsed = end - Date.parse(agent.started_at);
  return elapsed >= 1000 ? duration(elapsed) : "";
}

type StripProps = {
  agents: readonly SubAgent[];
  /** The sub-agents that wait for the person, by id, with what each waits for. */
  waiting: ReadonlyMap<string, string>;
  onOpen: (agent: SubAgent) => void;
  onStop: (agent: SubAgent) => void;
  heldRef: RefObject<CompactPopoverFocus>;
};

export function SubAgentStrip(props: StripProps) {
  const { agents, waiting, onOpen, heldRef } = props;
  const running = runningTree(agents).map(({ agent }) => agent);
  const [first] = running;
  const now = useNow(!!first);
  const { attachTrigger, attachContent, noteLeaving } =
    useCompactPopoverFocus(heldRef);
  if (!first) return null;
  if (running.length > 1) {
    return (
      <SubAgentList
        {...props}
        running={running}
        now={now}
        attachTrigger={attachTrigger}
        noteLeaving={noteLeaving}
        attachContent={attachContent}
      />
    );
  }
  const needs = waiting.get(first.id);
  const time = needs ? "" : clock(first, now);
  return (
    <button
      ref={attachTrigger}
      type="button"
      className="chat-plan-pill chat-subagent-pill"
      data-sub-agent={STRIP_OPENER}
      aria-label={`${first.title}, ${needs ?? "working"}${time && `, ${time}`}`}
      onMouseDown={(event) => event.preventDefault()}
      onClick={() => onOpen(first)}
    >
      <span className="chat-plan-pill-icon" aria-hidden="true">
        <span className="chat-plan-pill-mark inline-flex">
          {needs ? <StatusDot tone="attention" size={6} /> : <Spinner />}
        </span>
        <ChevronRight className="chat-chevron" />
      </span>
      <span className="chat-plan-pill-count">{first.title}</span>
      {(needs || time) && (
        <>
          <span className="chat-plan-pill-separator" aria-hidden="true">
            ·
          </span>
          <span className="chat-plan-pill-now">{needs ?? time}</span>
        </>
      )}
    </button>
  );
}

function SubAgentList({
  agents,
  waiting,
  onOpen,
  onStop,
  running,
  now,
  attachTrigger,
  noteLeaving,
  attachContent,
}: Omit<StripProps, "heldRef"> & {
  running: readonly SubAgent[];
  now: number;
  attachTrigger: (element: HTMLButtonElement | null) => () => void;
  noteLeaving: ReturnType<typeof useCompactPopoverFocus>["noteLeaving"];
  attachContent: ReturnType<typeof useCompactPopoverFocus>["attachContent"];
}) {
  const [open, setOpen] = useState(false);
  const waits = running.filter((agent) => waiting.has(agent.id));
  const working = running.filter((agent) => !waiting.has(agent.id));
  const finished = agents.filter((agent) => agent.status !== "running");
  function row(agent: SubAgent) {
    const running = agent.status === "running";
    const needs = running && waiting.get(agent.id);
    const detail = subAgentSecondLine(
      { status: agent.status, run: agent.runs, detail: agent.detail },
      agent,
      {
        needsApproval: needs === REQUEST_WAIT.approval,
        needsReply: needs === REQUEST_WAIT.question,
      },
    );
    const Icon =
      agent.status === "running" ? undefined : FINISHED_ICON[agent.status];
    const state =
      agent.status === "running"
        ? needs || "Working"
        : FINISHED_LABEL[agent.status];
    const seconds = clock(agent, now);
    return (
      <CompactPopoverRow
        key={agent.id}
        ref={noteLeaving}
        icon={
          Icon ? (
            <Icon
              size={12}
              aria-hidden
              data-tone={agent.status === "failed" ? "error" : undefined}
            />
          ) : needs ? (
            <StatusDot tone="attention" size={6} />
          ) : (
            <Spinner size={12} />
          )
        }
        title={agent.title}
        label={[agent.title, state, detail.text?.trim(), seconds]
          .filter(Boolean)
          .join(", ")}
        detail={detail.text?.trim()}
        detailTone={detail.tone === "error" ? "error" : undefined}
        meta={seconds}
        onOpen={() => {
          setOpen(false);
          onOpen(agent);
        }}
        trailing={
          running &&
          agent.capabilities.stop && (
            <IconButton
              label={`Stop ${agent.title}`}
              variant="ghost"
              size="icon-row-action"
              tooltipSide="top"
              onClick={() => onStop(agent)}
            >
              <Square className="chat-stop-mark" fill="currentColor" />
            </IconButton>
          )
        }
      />
    );
  }
  return (
    <CompactPopover open={open} onOpenChange={setOpen}>
      <CompactPopoverTrigger asChild>
        <button
          ref={attachTrigger}
          type="button"
          className="chat-plan-pill chat-subagent-pill"
          data-sub-agent={STRIP_OPENER}
          onMouseDown={(event) => event.preventDefault()}
        >
          <span className="chat-plan-pill-icon" aria-hidden="true">
            {waits.length > 0 ? (
              <span className="chat-plan-pill-mark">
                <StatusDot tone="attention" size={6} />
              </span>
            ) : (
              <Bot size={14} className="chat-plan-pill-mark" />
            )}
            <ChevronUp className="chat-chevron" />
          </span>
          <span className="chat-plan-pill-count" aria-live="polite">
            <CrossfadeText>
              {stripWords(running.length, waits.length)}
            </CrossfadeText>
          </span>
        </button>
      </CompactPopoverTrigger>
      <CompactPopoverContent
        ref={attachContent}
        wide
        aria-label="Running sub-agents"
      >
        {waits.length > 0 && (
          <CompactPopoverGroup label="Needs you">
            {waits.map(row)}
          </CompactPopoverGroup>
        )}
        {working.length > 0 && (
          <CompactPopoverGroup label="Working">
            {working.map(row)}
          </CompactPopoverGroup>
        )}
        {finished.length > 0 && (
          <Disclosure
            variant="compact-list"
            label={
              <>
                <Count>{finished.length}</Count> finished
              </>
            }
          >
            <CompactPopoverGroup label="Finished">
              {finished.map(row)}
            </CompactPopoverGroup>
          </Disclosure>
        )}
      </CompactPopoverContent>
    </CompactPopover>
  );
}
