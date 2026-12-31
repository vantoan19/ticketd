import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { useEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { useGroupedListFocus } from "@/components/ui/use-grouped-list";
import { TRIGGER_ID } from "@/features/automations/canvas-layout";
import type {
  AutomationAgent,
  AutomationRunDetail,
} from "@/features/automations/client";
import { stepPaths } from "@/features/automations/client";
import { statusText } from "@/features/automations/automation-text";
import { stepCard, triggerCard } from "@/features/automations/flow-cards";
import { StepMark } from "@/features/automations/RunCanvas";
import {
  everyStep,
  runStatusText,
  STEP_STATE_LABELS,
  stepPlaces,
  stepStates,
  took,
  wasTakenOver,
} from "@/features/automations/runs-model";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import type { Project, ProjectStatusColumn } from "@/lib/api/client";

const when = (timestamp: string) =>
  new Date(timestamp).toLocaleString("en-US", {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });

/** What the trigger did, as the first entry says it. */
function happened(
  run: AutomationRunDetail,
  projects?: Project[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
) {
  const { trigger } = run.definition;
  if (trigger?.kind === "status_changed" && trigger.to)
    return `Moved to ${statusText(trigger.to, trigger.to_project_status, projects, workspaceStatuses)}`;
  if (trigger?.kind === "tag_added") return `Tag ${trigger.tag} added`;
  if (trigger?.kind === "tag_removed") return `Tag ${trigger.tag} removed`;
  return triggerCard(trigger).title;
}

/**
 * The run as one list beside its canvas: the trigger and each step reached, in
 * order, with how it ended and how long it took. The chosen one also says why.
 */
export function RunTimeline({
  run,
  agents,
  projects,
  selected,
  onSelect,
  onOpenChat,
  onEditAgent,
  onClose,
}: {
  run: AutomationRunDetail;
  agents: AutomationAgent[];
  /** Named in the entries, once they are read. */
  projects?: Project[] | undefined;
  selected: string | null;
  onSelect: (id: string) => void;
  onOpenChat: (chatId: string) => void;
  /** Opens the settings of the agent whose step failed. */
  onEditAgent?: ((agentId: string) => void) | undefined;
  onClose: () => void;
}) {
  const catalog = useHarnessCatalog();
  const workspaceStatuses = useWorkspaceStatusColumns();
  const scroll = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLOListElement>(null);
  const steps = new Map(
    everyStep(run.definition.steps).map((step) => [step.id, step]),
  );
  const card = (id: string) => {
    const step = steps.get(id);
    return step && stepCard(step, agents, projects, catalog, workspaceStatuses);
  };
  const focus = useGroupedListFocus(
    list,
    [TRIGGER_ID, ...run.steps.map((record) => record.step_id)],
    "list-move",
    selected ?? undefined,
  );
  // The chosen entry is brought into view when the choice changes, and again
  // when the pane changes size, as when a narrow window puts it under the canvas.
  useEffect(() => {
    const box = scroll.current;
    if (!box) return;
    const reveal = () => {
      const item = box.querySelector("[data-inspected]");
      if (!item) return;
      const view = box.getBoundingClientRect();
      const entry = item.getBoundingClientRect();
      if (entry.top < view.top) box.scrollTop -= view.top - entry.top;
      else if (entry.bottom > view.bottom)
        box.scrollTop += entry.bottom - view.bottom + 6;
    };
    reveal();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(reveal);
    observer.observe(box);
    return () => observer.disconnect();
  }, [selected]);
  /** "2 of 3" for an agent's step whose name comes up again. */
  const rounds = new Map<string, string>();
  const agentSteps = new Map<string, string[]>();
  // Said once a name has come up again. Counted in the definition, so a round not
  // reached yet is in the total.
  const reached = new Map<string, number>();
  for (const { step_id } of run.steps) {
    const name = card(step_id)?.title;
    if (name) reached.set(name, (reached.get(name) ?? 0) + 1);
  }
  for (const { id, kind } of steps.values()) {
    const name = card(id)?.title;
    if (name && kind === "run_agent")
      agentSteps.set(name, [...(agentSteps.get(name) ?? []), id]);
  }
  for (const [name, ids] of agentSteps)
    if ((reached.get(name) ?? 0) > 1)
      ids.forEach((id, at) => rounds.set(id, `${at + 1} of ${ids.length}`));
  const title = run.ticket?.title ?? run.definition.name;
  const total = took(run.started_at, run.ended_at);
  const unreached =
    selected &&
    steps.has(selected) &&
    !run.steps.some((record) => record.step_id === selected)
      ? selected
      : null;
  const unreachedState = unreached ? stepStates(run).get(unreached) : undefined;
  return (
    <aside
      className="mgmt-timeline"
      aria-label="Timeline"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.stopPropagation();
        onClose();
      }}
    >
      <div className="mgmt-timeline-top">
        <h3>Timeline</h3>
        {/* Named here only where the list has no room to say it. */}
        <span className="auto-timeline-ticket">{title}</span>
        <IconButton label="Close timeline" onClick={onClose}>
          <DesktopIcon name="X" />
        </IconButton>
      </div>
      <div className="mgmt-timeline-scroll q-scroll" ref={scroll}>
        <div className="mgmt-timeline-context">
          <p>{title}</p>
          <p className="mgmt-timeline-status">{runStatusText(run)}</p>
          <div>
            <span>
              {run.started_at ? (
                <time dateTime={run.started_at}>{when(run.started_at)}</time>
              ) : (
                "Waiting to start"
              )}
            </span>
            {total && <span>{total} total</span>}
          </div>
        </div>
        {!run.started_at && !run.steps.length ? (
          <p className="mgmt-timeline-waiting">
            Steps appear here as the run starts.
          </p>
        ) : (
          <ol
            ref={list}
            className="mgmt-timeline-list"
            aria-label="Steps reached"
          >
            <li data-inspected={selected === TRIGGER_ID || undefined}>
              <button
                type="button"
                className="mgmt-timeline-step"
                aria-current={selected === TRIGGER_ID ? "step" : undefined}
                {...focus.item(TRIGGER_ID)}
                onClick={() => onSelect(TRIGGER_ID)}
              >
                <DesktopIcon name="CircleDot" size={14} />
                <span>
                  <strong>{happened(run, projects, workspaceStatuses)}</strong>
                  <small>Trigger</small>
                </span>
              </button>
            </li>
            {run.steps.map((record, index) => {
              const id = record.step_id;
              const step = steps.get(id);
              const shown = card(id);
              if (!step || !shown) return null;
              const chosen = selected === id;
              const next = run.steps[index + 1];
              const paths = stepPaths(step);
              const takenOver = wasTakenOver(run, record);
              // A failure path with no steps on it leaves only the run's end
              // to tell by.
              const handled =
                record.status === "failed" &&
                !!paths.on_failure &&
                (paths.on_failure.length
                  ? paths.on_failure.some((item) => item.id === next?.step_id)
                  : run.status === "completed");
              const branch =
                step.kind === "if" && next
                  ? paths.yes?.some((item) => item.id === next.step_id)
                    ? "Yes"
                    : "No"
                  : null;
              const state = takenOver
                ? "Taken over"
                : STEP_STATE_LABELS[record.status];
              const time = took(record.started_at, record.ended_at);
              const failedAgent =
                record.status === "failed" && step.kind === "run_agent"
                  ? agents.find((agent) => agent.id === step.agent_id)
                  : undefined;
              return (
                <li key={id} data-inspected={chosen || undefined}>
                  <button
                    type="button"
                    className="mgmt-timeline-step"
                    aria-current={chosen ? "step" : undefined}
                    {...focus.item(id)}
                    onClick={() => onSelect(id)}
                  >
                    {takenOver ? (
                      <span className="contents text-violet">
                        <DesktopIcon name="UserRound" size={14} />
                      </span>
                    ) : (
                      <StepMark state={record.status} />
                    )}
                    <span>
                      <strong>{shown.title}</strong>
                      <small>
                        {[state, branch, rounds.get(id)]
                          .filter(Boolean)
                          .join(" · ")}
                      </small>
                    </span>
                    {time && (
                      <time className="mgmt-timeline-duration">{time}</time>
                    )}
                  </button>
                  {chosen && (
                    <div className="mgmt-timeline-note">
                      {record.reason && <p>{record.reason}</p>}
                      {handled && (
                        <p>
                          {run.status === "completed"
                            ? "The failure path ran and the automation completed."
                            : "The run continued on this step’s failure path."}
                        </p>
                      )}
                      {branch && next && (
                        <p>
                          Continued on the {branch} branch to{" "}
                          {card(next.step_id)?.title}.
                        </p>
                      )}
                      {!record.reason && !branch && shown.detail && (
                        <p>{shown.detail}</p>
                      )}
                      <div className="flex flex-wrap gap-2 empty:hidden">
                        {record.chat_id && (
                          <Button
                            variant="outline"
                            size="compact"
                            onClick={() => onOpenChat(record.chat_id ?? "")}
                          >
                            <DesktopIcon name="MessageSquareText" size={14} />
                            Open Chat
                          </Button>
                        )}
                        {failedAgent && onEditAgent && (
                          <Button
                            variant="outline"
                            size="compact"
                            onClick={() => onEditAgent(failedAgent.id)}
                          >
                            <DesktopIcon name="Pencil" size={14} />
                            Edit agent
                          </Button>
                        )}
                      </div>
                    </div>
                  )}
                </li>
              );
            })}
          </ol>
        )}
        {unreached && unreachedState && (
          <section
            className="mgmt-timeline-unreached"
            aria-label="Selected step outside the timeline"
            data-inspected
          >
            <span className="mgmt-unreached-caption">Selected on canvas</span>
            <h4>
              <StepMark state={unreachedState} size={16} />
              {card(unreached)?.title}
            </h4>
            <p>
              {unreachedState === "not_run"
                ? "This step did not run."
                : "This step has not started yet."}
            </p>
            <small>{stepPlaces(run.definition.steps).get(unreached)}</small>
          </section>
        )}
      </div>
    </aside>
  );
}
