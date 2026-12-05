import { useState } from "react";
import {
  Activity,
  LoaderCircle,
  Plug,
  Server,
  Square,
  Terminal,
  Workflow,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import {
  useChatClient,
  type BackgroundTask,
  type BackgroundTaskKind,
} from "@/features/chats/client";
import {
  isPersistent,
  KIND_WORDS,
  outcomeWord,
  taskClock,
} from "@/features/chats/activity-tree";
import type { OpenChatFile } from "@/features/chats/chat-file-tabs";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

const KIND_ICONS: Record<BackgroundTaskKind, LucideIcon> = {
  command: Terminal,
  monitor: Activity,
  mcp_task: Plug,
  workflow: Workflow,
  daemon: Server,
  other: Terminal,
};

/**
 * One background task: a single 28px line with its kind icon (a spinner while a
 * finite task runs), its title, and a clock or outcome. Stop appears on hover or
 * focus where the harness can stop one task; elsewhere the row explains why.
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
    <Button
      variant="ghost"
      size="compact"
      aria-label={label}
      data-chat-tree-select="task"
      onClick={(event) =>
        openFile(
          { kind: "background-task", taskId: task.id, title: task.title },
          event.currentTarget,
        )
      }
    >
      {running && !persistent ? (
        <LoaderCircle className="chat-spin" aria-hidden />
      ) : (
        <Icon aria-hidden />
      )}
      <span
        className="chat-tree-leaf-title truncate"
        data-command={isCommand || undefined}
      >
        {task.title}
      </span>
      {persistent ? (
        <span className="chat-tree-suffix">Monitoring</span>
      ) : outcome ? (
        <span className="chat-tree-suffix" data-outcome="">
          {outcome}
        </span>
      ) : (
        clock && (
          <span className="chat-tree-suffix" data-clock="">
            {clock}
          </span>
        )
      )}
    </Button>
  );
  return (
    <li
      className="chat-tree-leaf"
      data-settled={!running || undefined}
      data-can-stop={canStop || undefined}
    >
      <div className="chat-tree-row">
        <span data-chat-tree-branch="" />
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
      </div>
      {canStop && (
        <IconButton
          size="icon-row-action"
          label={`Stop ${task.title}`}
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
        <p role="alert" className="chat-tree-leaf-failure">
          {failure.title}. {failure.sentence}
        </p>
      )}
    </li>
  );
}
