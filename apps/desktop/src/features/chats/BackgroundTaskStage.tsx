import {
  useCallback,
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type UIEvent,
} from "react";
import {
  ArrowDownToLine,
  Check,
  Copy,
  Info,
  LoaderCircle,
  Square,
  Unplug,
  WrapText,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { useCopy } from "@/components/ui/use-copy";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { formatTime } from "@/lib/format";
import { BackgroundTasksContext } from "./background-task-context";
import {
  isOutcome,
  isPersistent,
  KIND_ICONS,
  KIND_WORDS,
  showsClock,
  taskElapsed,
  taskState,
} from "./background-task-words";
import { useChatClient, type BackgroundTask, type ChatClient } from "./client";
import { binarySize, duration, plainOutput } from "./model";
import { useNow } from "./use-now";
import { useTaskOutput } from "./background-task-output";
import "./background-task.css";

/** The head's state word: a stopped task says who stopped it. */
function headState(task: BackgroundTask, harness: string) {
  if (task.state !== "stopped") return taskState(task);
  switch (task.stopped_by) {
    case "person":
      return "Stopped by you";
    case "ticketd":
      return "Stopped by ticketd";
    case "main_agent":
      return "Stopped by the agent";
    case "harness":
      return `Stopped by ${harness}`;
    default:
      return "Stopped";
  }
}

function Meta({
  task,
  owner,
  harness,
}: {
  task: BackgroundTask;
  owner: string;
  harness: string;
}) {
  const now = useNow(task.state === "running" && showsClock(task));
  const elapsed = showsClock(task) ? taskElapsed(task, now) : null;
  const started = new Date(task.started_at);
  return (
    <div className="task-log-meta">
      <span
        className="task-log-state"
        data-outcome={isOutcome(task) ? "" : undefined}
      >
        {headState(task, harness)}
      </span>
      {task.exit_code != null &&
      (task.state === "completed" || task.state === "failed") ? (
        <span>Exit {task.exit_code}</span>
      ) : (
        elapsed !== null && (
          <span className="task-log-clock">{duration(elapsed)}</span>
        )
      )}
      <span>{KIND_WORDS[task.kind]}</span>
      <span>
        Started by {owner}
        {Number.isNaN(started.getTime()) ? "" : ` at ${formatTime(started)}`}
      </span>
    </div>
  );
}

function sourceWords(task: BackgroundTask, harness: string) {
  if (task.state === "lost") return "Output stopped when ticketd quit";
  if (task.output_source === "file")
    return "Read-only from the task’s output file";
  if (task.output_source === "rpc") return `Streamed by ${harness}`;
  return null;
}

/**
 * Where the output comes from, as the footer's second word: Claude Code's
 * recorded file, or the id the harness gave the call that holds it.
 */
function outputId(task: BackgroundTask, harness: string) {
  if (task.output_file) return task.output_file;
  if (task.output_source !== "rpc" && task.state !== "lost") return null;
  const [thread, item] = task.native_id.split(":");
  if (harness === "Codex")
    return thread && item
      ? `command ${item} · thread ${thread}`
      : `command ${task.native_id}`;
  if (harness === "Antigravity") return `execute call ${task.native_id}`;
  return null;
}

/** The Log & Details tab of one background task. */
export function BackgroundTaskStage({
  chatId,
  taskId,
}: {
  chatId: string;
  taskId: string;
}) {
  const client = useChatClient();
  const { tasks, harness, owner } = useContext(BackgroundTasksContext);
  const task = tasks.find((one) => one.id === taskId);
  if (!task)
    return (
      <div className="chat-file-stage task-log">
        <p className="task-log-gone">This task is no longer listed.</p>
      </div>
    );
  return (
    <TaskLog
      client={client}
      chatId={chatId}
      task={task}
      harness={harness}
      owner={task.owner ? (owner(task.owner) ?? "a sub-agent") : "Main Chat"}
    />
  );
}

function TaskLog({
  client,
  chatId,
  task,
  harness,
  owner,
}: {
  client: ChatClient;
  chatId: string;
  task: BackgroundTask;
  harness: string;
  owner: string;
}) {
  const running = task.state === "running";
  const { log, failure, retry } = useTaskOutput(
    client,
    chatId,
    task.id,
    running,
    task.output_source,
  );
  const [wrap, setWrap] = useState(false);
  const [following, setFollowing] = useState(true);
  const view = useRef<HTMLPreElement>(null);
  const text = plainOutput(log.text);
  useLayoutEffect(() => {
    const out = view.current;
    if (out && following) out.scrollTop = out.scrollHeight;
  }, [text, following]);
  const onScroll = useCallback((event: UIEvent<HTMLPreElement>) => {
    const out = event.currentTarget;
    setFollowing(out.scrollHeight - out.scrollTop - out.clientHeight < 8);
  }, []);
  const { copied, error: copyError, copy } = useCopy();
  const [stopping, setStopping] = useState(false);
  const [stopFailure, setStopFailure] = useState<FailureDescription>();
  const Icon = KIND_ICONS[task.kind];
  const command = task.command ?? "";
  const mono = !task.title || task.title === command;
  const title = task.title || command;
  const spinning = running && !isPersistent(task);
  const ended = task.ended_at ? new Date(task.ended_at) : null;
  const source = sourceWords(task, harness);
  const id = outputId(task, harness);
  const lines = text ? text.replace(/\n$/, "").split("\n").length : 0;
  const stop = () => {
    setStopping(true);
    setStopFailure(undefined);
    client.stopBackgroundTask(chatId, task.id).catch((error: unknown) => {
      setStopping(false);
      setStopFailure(describeFailure(error, "stop the task"));
    });
  };
  return (
    <div className="chat-file-stage task-log" aria-label={title} role="region">
      <div className="task-log-head">
        <div className="task-log-title-row">
          <span className="task-log-icon" aria-hidden>
            {spinning ? (
              <LoaderCircle size={12} className="chat-spin" />
            ) : (
              <Icon size={16} />
            )}
          </span>
          <h3 className="task-log-title" data-mono={mono ? "" : undefined}>
            {title}
          </h3>
          {task.stoppable && (
            <Button
              type="button"
              variant="outline"
              size="compact"
              aria-label="Stop task"
              disabled={stopping && running}
              onClick={stop}
            >
              <Square
                className="chat-stop-mark"
                fill="currentColor"
                aria-hidden
              />
              <span className="task-log-label">Stop task</span>
            </Button>
          )}
        </div>
        <Meta task={task} owner={owner} harness={harness} />
        {command && (
          <pre className="task-log-cmd">
            <span className="task-log-prompt" aria-hidden>
              $
            </span>
            {command}
            <IconButton
              label="Copy command"
              size="icon-row-action"
              onClick={() => void copy("Command", command)}
            >
              <Copy aria-hidden />
            </IconButton>
          </pre>
        )}
        {running && !task.stoppable && !isPersistent(task) && (
          <p className="task-log-note">
            <Info size={12} aria-hidden />
            <span>
              <strong>{harness} can’t stop one background task.</strong> Stop in
              the composer ends the turn and every task it started.
            </span>
          </p>
        )}
        {task.state === "lost" && (
          <p className="task-log-note">
            <Unplug size={12} aria-hidden />
            <span>
              <strong>
                ticketd lost contact with this task when it quit
                {ended && !Number.isNaN(ended.getTime())
                  ? ` at ${formatTime(ended)}`
                  : ""}
                .
              </strong>{" "}
              It may still be running. Below is the output ticketd had read.
            </span>
          </p>
        )}
        {stopFailure && <FailureState size="inline" failure={stopFailure} />}
      </div>
      <div className="task-log-bar">
        {running ? (
          <span className="task-log-follow">
            <ArrowDownToLine size={14} aria-hidden />
            {following ? "Following output" : "Paused · End to follow"}
          </span>
        ) : (
          <span className="task-log-follow" data-ended="">
            {!ended || Number.isNaN(ended.getTime())
              ? "Not following"
              : `${task.state === "lost" ? "Last read" : "Ended"} ${formatTime(ended)}`}
          </span>
        )}
        <div className="task-log-actions">
          <Button
            type="button"
            variant="ghost"
            size="compact-caption"
            aria-pressed={wrap}
            onClick={() => setWrap(!wrap)}
          >
            <WrapText aria-hidden />
            <span className="task-log-label">Wrap</span>
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="compact-caption"
            onClick={() => void copy("Output", text)}
          >
            {copied === "Output" ? <Check aria-hidden /> : <Copy aria-hidden />}
            <span className="task-log-label">Copy output</span>
          </Button>
        </div>
      </div>
      {failure ? (
        <FailureState failure={failure} onRetry={retry} />
      ) : (
        <pre
          ref={view}
          className="task-log-out"
          data-wrap={wrap ? "" : undefined}
          role="region"
          aria-label="Output"
          tabIndex={0}
          onScroll={onScroll}
          onKeyDown={(event) => {
            if (event.key === "End") setFollowing(true);
          }}
        >
          {text}
          {!text && !running && (
            <span className="task-log-empty">No output.</span>
          )}
          {running && <span className="task-log-caret" aria-hidden />}
        </pre>
      )}
      {(source || copyError) && (
        <div className="task-log-foot">
          {source && <span>{source}</span>}
          {id && <span className="task-log-path">{id}</span>}
          {log.truncated && (
            <span className="task-log-cap">
              Last {lines.toLocaleString()} lines ·{" "}
              {binarySize(new TextEncoder().encode(log.text).length)}
            </span>
          )}
          {copyError && (
            <span className="sr-only" role="status">
              {copyError}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
