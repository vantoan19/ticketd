import { ChevronRight } from "@/features/chats/icons";
import { useNow } from "./use-now";
import {
  isOutcome,
  showsClock,
  taskElapsed,
  taskState,
} from "./background-task-words";
import type { BackgroundTask } from "./client";
import { duration } from "./model";

/**
 * The originating Step's one suffix: `Background · Running · 2m 13s ›`. It opens
 * the task's log tab and never spins, so a turn keeps its one live spinner.
 */
export function BackgroundTaskBadge({
  task,
  onOpen,
}: {
  task: BackgroundTask;
  onOpen: (opener: HTMLElement) => void;
}) {
  const live = task.state === "running" && showsClock(task);
  const now = useNow(live);
  const elapsed = showsClock(task) ? taskElapsed(task, now) : null;
  const clock = elapsed === null ? "" : duration(elapsed);
  const state = taskState(task);
  return (
    <>
      <button
        type="button"
        className="task-badge"
        aria-label={`Background task, ${state.toLowerCase()}${clock ? `, ${clock}` : ""}. Opens its log.`}
        onClick={(event) => onOpen(event.currentTarget)}
      >
        <span className="task-badge-prefix" aria-hidden>
          Background <span className="task-badge-sep">·</span>
        </span>
        <span
          className="task-badge-state"
          data-outcome={isOutcome(task) ? "" : undefined}
        >
          {state}
        </span>
        {clock && (
          <>
            <span className="task-badge-sep" aria-hidden>
              ·
            </span>
            <span className="task-badge-clock">{clock}</span>
          </>
        )}
        <ChevronRight size={12} className="task-badge-chevron" aria-hidden />
      </button>
      {/* A button's label is not announced when it changes; this says the state does. */}
      <span className="sr-only" role="status">
        {state}
      </span>
    </>
  );
}
