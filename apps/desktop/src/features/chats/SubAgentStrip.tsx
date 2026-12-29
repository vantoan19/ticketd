import {
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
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
  CompactPopoverContent,
  CompactPopoverGroup,
  CompactPopoverRow,
} from "@/components/ui/compact-popover";
import { Count } from "@/components/ui/count";
import { Disclosure } from "@/components/ui/disclosure";
import { CrossfadeText } from "@/components/ui/motion";
import { Spinner } from "@/components/ui/spinner";
import { IconButton } from "@/components/ui/icon-button";
import { Popover, PopoverTrigger } from "@/components/ui/popover";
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

/** A departing row's position, or 0 for the pill. The Chat uses this when the entire strip leaves. */
export type StripFocus = number | null;

const ROW = '[data-slot="compact-popover-primary"]';

function openRows(content: HTMLElement | null | undefined) {
  return [...(content?.querySelectorAll<HTMLButtonElement>(ROW) ?? [])].filter(
    (row) => !row.closest("[inert]"),
  );
}

function useNoteLeaving(heldRef: RefObject<StripFocus>) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      return () => {
        const active = document.activeElement;
        if (!element.contains(active)) return;
        const primary = element.querySelector<HTMLButtonElement>(ROW);
        heldRef.current = primary
          ? Math.max(
              0,
              openRows(element.closest("[role='dialog']")).indexOf(primary),
            )
          : 0;
      };
    },
    [heldRef],
  );
}

type StripProps = {
  agents: readonly SubAgent[];
  /** The sub-agents that wait for the person, by id, with what each waits for. */
  waiting: ReadonlyMap<string, string>;
  onOpen: (agent: SubAgent) => void;
  onStop: (agent: SubAgent) => void;
  heldRef: RefObject<StripFocus>;
};

export function SubAgentStrip(props: StripProps) {
  const { agents, waiting, onOpen, heldRef } = props;
  const running = runningTree(agents).map(({ agent }) => agent);
  const [first] = running;
  const now = useNow(!!first);
  const noteLeaving = useNoteLeaving(heldRef);
  const pill = useRef<HTMLButtonElement | null>(null);
  const content = useRef<HTMLDivElement>(null);
  const attachPill = useCallback(
    (element: HTMLButtonElement | null) => {
      pill.current = element;
      const cleanup = noteLeaving(element);
      return () => {
        cleanup?.();
        pill.current = null;
      };
    },
    [noteLeaving],
  );

  // Move to the next live row, the remaining pill, or let the Chat focus its composer.
  useLayoutEffect(() => {
    const at = heldRef.current;
    if (at === null || !first) return;
    heldRef.current = null;
    if (document.activeElement && document.activeElement !== document.body)
      return;
    const rows = openRows(content.current);
    (rows[Math.min(at, rows.length - 1)] ?? pill.current)?.focus();
  });

  if (!first) return null;
  if (running.length > 1) {
    return (
      <SubAgentList
        {...props}
        running={running}
        now={now}
        attachPill={attachPill}
        noteLeaving={noteLeaving}
        content={content}
      />
    );
  }
  const needs = waiting.get(first.id);
  const time = needs ? "" : clock(first, now);
  return (
    <button
      ref={attachPill}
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
  attachPill,
  noteLeaving,
  content,
}: Omit<StripProps, "heldRef"> & {
  running: readonly SubAgent[];
  now: number;
  attachPill: (element: HTMLButtonElement | null) => () => void;
  noteLeaving: ReturnType<typeof useNoteLeaving>;
  content: RefObject<HTMLDivElement | null>;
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
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          ref={attachPill}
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
      </PopoverTrigger>
      <CompactPopoverContent ref={content} wide aria-label="Running sub-agents">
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
    </Popover>
  );
}
