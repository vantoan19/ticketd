import {
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import type { LucideIcon } from "lucide-react";
import {
  Activity,
  ChevronRight,
  ChevronUp,
  Info,
  LoaderCircle,
  Plug,
  Server,
  Square,
  Terminal,
  Workflow,
} from "@/lib/icons";
import { CrossfadeText } from "@/components/ui/motion";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { StatusDot } from "@/components/ui/status-dot";
import {
  agentDepth,
  isQuiet,
  kindCounts,
  kindWord,
  liveTasks,
  taskClock,
  taskTitle,
} from "@/features/chats/background-tasks";
import type { BackgroundTask, ChatState } from "@/features/chats/client";
import { HarnessMark } from "@/features/chats/HarnessMark";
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
}: {
  chat: Pick<ChatState, "background_tasks" | "sub_agents" | "harness">;
  onOpen: (task: BackgroundTask, opener?: HTMLElement) => void;
  onStop: (task: BackgroundTask) => void;
}) {
  const [open, setOpen] = useState(false);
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
      <LoaderCircle className="chat-spin chat-plan-pill-mark" />
    );
  if (live.length === 1) {
    const time = isQuiet(first) ? "Monitoring" : taskClock(first, now);
    return (
      <button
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
  /** ↑ and ↓ move between the list's rows; Enter opens one natively. */
  const move = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const rows = [
      ...event.currentTarget.querySelectorAll<HTMLElement>(".chat-task-item"),
    ];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    const target =
      at < 0 ? undefined : rows[at + (event.key === "ArrowDown" ? 1 : -1)];
    if (!target) return;
    event.preventDefault();
    target.focus();
  };
  const owners: (string | null)[] = [
    null,
    ...chat.sub_agents.map((agent) => agent.id),
  ].filter((owner) => live.some((task) => (task.owner ?? null) === owner));
  const cannotStop = !live.some((task) => task.stoppable);
  const groups: ReactNode[] = owners.map((owner) => {
    const agent = chat.sub_agents.find((one) => one.id === owner);
    return (
      <li key={owner ?? "main"} className="chat-task-group-item">
        <p className="chat-task-group">
          {agent ? (
            <>
              <span className="chat-task-owner">{agent.title}</span>
              <span className="chat-task-depth">
                {`L${agentDepth(chat.sub_agents, agent.id) + 1}`}
              </span>
            </>
          ) : (
            <>
              <HarnessMark
                harness={chat.harness.id}
                {...(chat.harness.mark_id && { markId: chat.harness.mark_id })}
                name={chat.harness.name}
                className="chat-task-mark"
                decorative
              />
              <span className="chat-task-owner">Main Chat</span>
            </>
          )}
        </p>
        <ul className="chat-subagent-list">
          {live
            .filter((task) => (task.owner ?? null) === owner)
            .map((task) => {
              const Icon = KIND_ICON[task.kind];
              const quietTask = isQuiet(task);
              return (
                <li
                  key={task.id}
                  style={{ "--strip-indent": "8px" } as CSSProperties}
                >
                  <button
                    type="button"
                    className="chat-subagent-item chat-task-item"
                    aria-label={`Open ${kindWord(task.kind)} ${taskTitle(task)}, ${quietTask ? "monitoring" : "running"}`}
                    onClick={(event) => {
                      setOpen(false);
                      onOpen(task, event.currentTarget);
                    }}
                  >
                    <span className="chat-row-icon" aria-hidden="true">
                      {quietTask ? (
                        <Icon size={12} />
                      ) : (
                        <LoaderCircle size={12} className="chat-spin" />
                      )}
                    </span>
                    <span
                      className="chat-subagent-title chat-task-name"
                      data-command={readsAsCommand(task) ? "" : undefined}
                    >
                      {taskTitle(task)}
                    </span>
                    <span
                      className="chat-subagent-time chat-task-clock"
                      data-clock={quietTask ? undefined : ""}
                    >
                      {quietTask ? "Monitoring" : taskClock(task, now)}
                    </span>
                  </button>
                  {task.stoppable && (
                    <IconButton
                      label={`Stop ${taskTitle(task)}`}
                      variant="ghost"
                      size="icon-row-action"
                      tooltipSide="top"
                      onClick={() => onStop(task)}
                    >
                      <Square className="chat-stop-mark" fill="currentColor" />
                    </IconButton>
                  )}
                </li>
              );
            })}
        </ul>
      </li>
    );
  });
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          className="chat-plan-pill chat-subagent-pill chat-task-pill"
          data-sub-agent={TASK_PILL}
          aria-haspopup="dialog"
          aria-expanded={open}
          onMouseDown={(event) => event.preventDefault()}
        >
          <span className="chat-plan-pill-icon" aria-hidden="true">
            {renderMark()}
            <ChevronUp className="chat-chevron" />
          </span>
          <span
            className="chat-plan-pill-count chat-task-summary"
            aria-live="polite"
          >
            <CrossfadeText>{kindCounts(live)}</CrossfadeText>
          </span>
        </button>
      </PopoverTrigger>
      <PopoverContent
        side="top"
        align="start"
        sideOffset={8}
        aria-label="Running background tasks"
        variant="compact-form"
        className="w-90"
        onKeyDown={move}
      >
        <p className="chat-task-head">
          <span>Running background tasks</span>
          <span className="chat-task-total">{live.length}</span>
        </p>
        <ul className="chat-task-groups">{groups}</ul>
        {cannotStop && (
          <p className="chat-task-note">
            <Info size={12} aria-hidden />
            <span>{`${chat.harness.name} can't stop one background task. Stop in the composer ends the turn and every task.`}</span>
          </p>
        )}
      </PopoverContent>
    </Popover>
  );
}
