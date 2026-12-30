import { useContext, useState } from "react";
import { Square } from "@/lib/icons";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import { useChatClient, type BackgroundTask } from "@/features/chats/client";
import {
  isPersistent,
  KIND_ICONS,
  KIND_WORDS,
} from "@/features/chats/background-task-words";
import { outcomeWord, taskClock } from "@/features/chats/activity-tree";
import {
  ActiveChatTabContext,
  type OpenChatFile,
} from "@/features/chats/chat-file-tabs";
import { tabKey } from "@/features/tabs/owner-tabs";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/**
 * One background task: a uniform 30px single-line row with its 16px kind icon
 * (a spinner while a finite task runs), title, and right-aligned clock/outcome.
 */
export function TaskLeaf({
  chatId,
  harness,
  task,
  now,
  openFile,
}: {
  chatId: string;
  harness: string;
  task: BackgroundTask;
  now: number;
  openFile: OpenChatFile;
}) {
  const client = useChatClient();
  const activeTabKey = useContext(ActiveChatTabContext);
  const taskTarget = {
    kind: "background-task" as const,
    taskId: task.id,
    title: task.title,
  };
  const isSelected = activeTabKey === tabKey(taskTarget);
  const [stopping, setStopping] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const running = task.state === "running";
  const persistent = running && isPersistent(task);
  const clock = taskClock(task, now);
  const outcome = outcomeWord(task);
  const Icon = KIND_ICONS[task.kind];
  const state = persistent
    ? "monitoring"
    : running
      ? "running"
      : task.state === "completed"
        ? "completed"
        : (outcome ?? task.state).toLowerCase();
  const label = `${KIND_WORDS[task.kind]} ${task.title}, ${state}${running && !persistent && clock ? `, ${clock}` : ""}`;
  const isCommand = !!task.command && task.title === task.command;
  const canStop = running && task.stoppable;
  const row = (
    <button
      type="button"
      className="rail-row"
      data-rail-settled={!running || undefined}
      aria-label={label}
      aria-current={isSelected ? "true" : undefined}
      data-chat-tree-select="task"
      data-chat-task-id={task.id}
      onClick={(event) => openFile(taskTarget, event.currentTarget)}
    >
      <span className="rail-row-icon" aria-hidden>
        {running && !persistent ? <Spinner /> : <Icon />}
      </span>
      <span
        className="rail-row-label truncate"
        data-command={isCommand || undefined}
      >
        {task.title}
      </span>
      {persistent ? (
        <span className="rail-row-meta">Monitoring</span>
      ) : outcome ? (
        <span
          className="rail-row-meta"
          data-outcome=""
          data-tone={task.state === "failed" ? "error" : undefined}
        >
          {outcome}
        </span>
      ) : (
        clock && (
          <span className="rail-row-meta" data-clock="">
            {clock}
          </span>
        )
      )}
    </button>
  );
  return (
    <li
      className="chat-tree-leaf"
      data-settled={!running || undefined}
      data-can-stop={canStop || undefined}
    >
      {running && !task.stoppable ? (
        <Tooltip
          side="bottom"
          content={`${harness} can't stop one background task. Stop in the composer ends the turn and every task.`}
        >
          {row}
        </Tooltip>
      ) : (
        row
      )}
      {canStop && (
        <IconButton
          size="icon-row-action"
          label={`Stop ${task.title}`}
          // The design draws no tooltip: one would cover the row below.
          tooltipLabel=""
          data-chat-tree-stop=""
          busy={stopping}
          onClick={() => {
            if (stopping) return;
            setStopping(true);
            setFailure(null);
            void client.stopBackgroundTask(chatId, task.id).then(
              () => setStopping(false),
              (reason: unknown) => {
                setStopping(false);
                setFailure(describeFailure(reason, `stop ${task.title}`));
              },
            );
          }}
        >
          <Square className="chat-stop-mark" fill="currentColor" aria-hidden />
        </IconButton>
      )}
      {failure && (
        <p role="alert" className="rail-tree-failure">
          {failure.title}. {failure.sentence}
        </p>
      )}
    </li>
  );
}
