import { useState, type ReactNode, type RefObject } from "react";
import type { LucideIcon } from "lucide-react";
import {
  Activity,
  ChevronRight,
  ChevronUp,
  Info,
  Plug,
  Server,
  Square,
  Terminal,
  Workflow,
} from "@/lib/icons";
import { CrossfadeText } from "@/components/ui/motion";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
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
import { StatusDot } from "@/components/ui/status-dot";
import {
  isQuiet,
  kindCounts,
  kindWord,
  liveTasks,
  taskClock,
  taskTitle,
} from "@/features/chats/background-tasks";
import type { BackgroundTask, ChatState } from "@/features/chats/client";
import { useNow } from "@/features/chats/use-now";

const KIND_ICON: Record<BackgroundTask["kind"], LucideIcon> = {
  command: Terminal,
  monitor: Activity,
  mcp_task: Plug,
  workflow: Workflow,
  daemon: Server,
  other: Activity,
};

/** The `data-sub-agent`-style hook of the pill. */
export const TASK_PILL = "background-tasks";

/** A command reads in mono where the title is the command itself. */
const readsAsCommand = (task: BackgroundTask) =>
  !!task.command && task.title === task.command;

type BackgroundTaskPillProps = {
  chat: Pick<ChatState, "background_tasks" | "sub_agents" | "harness">;
  onOpen: (task: BackgroundTask, opener?: HTMLElement) => void;
  onStop: (task: BackgroundTask) => void;
  heldRef: RefObject<CompactPopoverFocus>;
};

/**
 * Running background tasks in the tray, in the plan pill's recipe. Shown only
 * while Chat details is hidden or the window is narrow, and only while a task
 * runs. One task names itself and opens its log; several count by kind
 * ("2 shells · 1 monitor") and open a list grouped by owner, each row with Open
 * and, where the harness can, Stop. The count is a polite live region: the
 * clocks are not read out.
 */
export function BackgroundTaskPill({
  chat,
  onOpen,
  onStop,
  heldRef,
}: BackgroundTaskPillProps) {
  const { attachTrigger, attachContent, getTrigger, noteLeaving } =
    useCompactPopoverFocus(heldRef);
  const live = liveTasks(chat);
  const now = useNow(live.length > 0);
  const [first] = live;
  if (!first) return null;
  const quiet = live.every(isQuiet);
  const renderMark = () =>
    quiet ? (
      <span className="chat-plan-pill-mark inline-flex items-center justify-center">
        <StatusDot tone="monitoring" size={6} />
      </span>
    ) : (
      <span className="chat-plan-pill-mark inline-flex">
        <Spinner />
      </span>
    );
  if (live.length === 1) {
    const time = isQuiet(first) ? "Monitoring" : taskClock(first, now);
    return (
      <button
        ref={attachTrigger}
        type="button"
        className="chat-plan-pill chat-subagent-pill chat-task-pill"
        data-sub-agent={TASK_PILL}
        aria-label={`${kindWord(first.kind)} ${taskTitle(first)}, ${isQuiet(first) ? "monitoring" : "running"}`}
        onMouseDown={(event) => event.preventDefault()}
        onClick={(event) => onOpen(first, event.currentTarget)}
      >
        <span className="chat-plan-pill-icon" aria-hidden="true">
          {renderMark()}
          <ChevronRight className="chat-chevron" />
        </span>
        <span
          className="chat-plan-pill-count chat-task-name"
          data-command={readsAsCommand(first) ? "" : undefined}
        >
          {taskTitle(first)}
        </span>
        {time && (
          <>
            <span className="chat-plan-pill-separator" aria-hidden="true">
              ·
            </span>
            <span
              className="chat-plan-pill-now chat-task-clock"
              data-clock={isQuiet(first) ? undefined : ""}
            >
              {time}
            </span>
          </>
        )}
      </button>
    );
  }
  return (
    <BackgroundTaskList
      chat={chat}
      onOpen={onOpen}
      onStop={onStop}
      live={live}
      now={now}
      mark={renderMark()}
      attachTrigger={attachTrigger}
      attachContent={attachContent}
      getTrigger={getTrigger}
      noteLeaving={noteLeaving}
    />
  );
}

function BackgroundTaskList({
  chat,
  onOpen,
  onStop,
  live,
  now,
  mark,
  attachTrigger,
  attachContent,
  getTrigger,
  noteLeaving,
}: Omit<BackgroundTaskPillProps, "heldRef"> & {
  live: BackgroundTask[];
  now: number;
  mark: ReactNode;
} & ReturnType<typeof useCompactPopoverFocus>) {
  const [open, setOpen] = useState(false);
  const titles = new Map(
    chat.sub_agents.map((agent) => [agent.id, agent.title]),
  );
  const owners = [
    ...new Set([
      null,
      ...titles.keys(),
      ...live.map((task) => task.owner ?? null),
    ]),
  ];
  const groups = owners
    .map((owner) => ({
      owner,
      tasks: live.filter((task) => (task.owner ?? null) === owner),
    }))
    .filter(({ tasks }) => tasks.length > 0);
  const cannotStop = !live.some((task) => task.stoppable);
  return (
    <CompactPopover open={open} onOpenChange={setOpen}>
      <CompactPopoverTrigger asChild>
        <button
          ref={attachTrigger}
          type="button"
          className="chat-plan-pill chat-subagent-pill chat-task-pill"
          data-sub-agent={TASK_PILL}
          aria-haspopup="dialog"
          aria-expanded={open}
          onMouseDown={(event) => event.preventDefault()}
        >
          <span className="chat-plan-pill-icon" aria-hidden="true">
            {mark}
            <ChevronUp className="chat-chevron" />
          </span>
          <span
            className="chat-plan-pill-count chat-task-summary"
            aria-live="polite"
          >
            <CrossfadeText>{kindCounts(live)}</CrossfadeText>
          </span>
        </button>
      </CompactPopoverTrigger>
      <CompactPopoverContent
        ref={attachContent}
        aria-label="Running background tasks"
      >
        {groups.map(({ owner, tasks }) => {
          return (
            <CompactPopoverGroup
              key={owner ?? "main"}
              label={
                groups.length > 1
                  ? owner
                    ? (titles.get(owner) ?? "Sub-agent")
                    : "Main Chat"
                  : undefined
              }
            >
              {tasks.map((task) => {
                const Icon = KIND_ICON[task.kind];
                const quietTask = isQuiet(task);
                const title = taskTitle(task);
                return (
                  <CompactPopoverRow
                    key={task.id}
                    ref={noteLeaving}
                    icon={
                      quietTask ? (
                        <Icon size={12} aria-hidden />
                      ) : (
                        <Spinner size={12} />
                      )
                    }
                    title={title}
                    titleStyle={readsAsCommand(task) ? "code" : undefined}
                    meta={quietTask ? "Monitoring" : taskClock(task, now)}
                    label={`Open ${kindWord(task.kind)} ${title}, ${quietTask ? "monitoring" : "running"}`}
                    onOpen={() => {
                      setOpen(false);
                      onOpen(task, getTrigger() ?? undefined);
                    }}
                    trailing={
                      task.stoppable && (
                        <IconButton
                          label={`Stop ${title}`}
                          variant="ghost"
                          size="icon-row-action"
                          tooltipSide="top"
                          onClick={() => onStop(task)}
                        >
                          <Square
                            className="chat-stop-mark"
                            fill="currentColor"
                          />
                        </IconButton>
                      )
                    }
                  />
                );
              })}
            </CompactPopoverGroup>
          );
        })}
        {cannotStop && (
          <p className="chat-task-note">
            <Info size={12} aria-hidden />
            <span>{`${chat.harness.name} can't stop one background task. Stop in the composer ends the turn and every task.`}</span>
          </p>
        )}
      </CompactPopoverContent>
    </CompactPopover>
  );
}
