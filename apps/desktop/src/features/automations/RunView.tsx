import type { WorkflowSetup } from "@/lib/api/ticket-types";
import { useWorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useSources } from "@/features/settings/sources/use-sources";
import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { IconButton } from "@/components/ui/icon-button";
import { ReturnCrumb } from "@/components/ui/list-header";
import { conditionsLine } from "@/features/automations/automation-text";
import {
  automationsClient,
  reported,
  type ReportRead,
  type AutomationAgent,
  type AutomationConnectorEffect,
  type AutomationRunDetail,
} from "@/features/automations/client";
import {
  cardName,
  focusCard,
  stepCard,
} from "@/features/automations/flow-cards";
import { RunAgainReview } from "@/features/automations/RunAgainReview";
import { TicketNavigation } from "@/features/tickets/navigation";
import { RunCanvas } from "@/features/automations/RunCanvas";
import { RunMark } from "@/features/automations/RunsList";
import {
  everyStep,
  namesProject,
  runStatusText,
} from "@/features/automations/runs-model";
import { RunTimeline } from "@/features/automations/RunTimeline";
import { TakenOverLine } from "@/features/automations/TakenOver";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { useChatRequests } from "@/features/chats/use-chats";
import { useWaitingDelay } from "@/lib/waiting";
import {
  client,
  type Project,
  type ProjectStatusColumn,
} from "@/lib/api/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";
import "./run-view.css";

const runPhase = (status: AutomationRunDetail["status"]) =>
  status === "queued" ? 0 : status === "running" ? 1 : 2;

/**
 * What to say of the steps that were running in `before` and have ended in
 * `after`: "Run agent: Triage finished". Nothing when none has.
 */
/**
 * What a run's Chat is allowed once the person takes it over, before they reply
 * (#387 3B4): Claude Code resumes as a new Chat does, Codex with the person's
 * own approval policy and sandbox (`supervisor.rs`, D11 and D3).
 */
/** The harness of the agent whose step ran in `chat`. */
function chatHarness(
  run: AutomationRunDetail,
  chat: string,
  agents: AutomationAgent[],
) {
  const record = run.steps.find((step) => step.chat_id === chat);
  const step = everyStep(run.definition.steps).find(
    (item) => item.id === record?.step_id,
  );
  return step?.kind === "run_agent"
    ? agents.find((agent) => agent.id === step.agent_id)?.harness
    : undefined;
}

function stepsEnded(
  before: AutomationRunDetail,
  after: AutomationRunDetail,
  agents: AutomationAgent[],
  projects?: Project[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
): string {
  const running = new Set(
    before.steps
      .filter((step) => step.status === "running")
      .map((step) => step.step_id),
  );
  const steps = everyStep(after.definition.steps);
  return after.steps
    .flatMap((record) => {
      const step = steps.find((item) => item.id === record.step_id);
      if (!step || !running.has(record.step_id) || record.status === "running")
        return [];
      const ended = record.status === "failed" ? "failed" : "finished";
      return `${cardName(stepCard(step, agents, projects, undefined, workspaceStatuses))} ${ended}`;
    })
    .join(". ");
}

/**
 * One run on the read-only canvas. It follows the Workspace, so each step's
 * status changes as the run goes. A run in progress can be stopped; a finished
 * one can be run again, which makes a new run and opens it.
 */
export function RunView({
  workflow,
  id,
  automationName,
  agents,
  expanded,
  single,
  onExpand,
  onReturn,
  onClose,
  onBack,
  onOpenRun,
  onEditAgent,
  onRead,
}: {
  id: string;
  workflow?: WorkflowSetup | undefined;
  automationName: string;
  agents: AutomationAgent[];
  expanded: boolean;
  single: boolean;
  onExpand: () => void;
  onReturn: () => void;
  onClose: () => void;
  /** Back to the Automation's runs. */
  onBack: () => void;
  onOpenRun: (id: string) => void;
  /** Opens an agent's settings, offered where its step failed. */
  onEditAgent?: ((agentId: string) => void) | undefined;
  /** How the reads this view makes by itself went. */
  onRead: ReportRead;
}) {
  const catalog = useHarnessCatalog();
  const openTicket = useContext(TicketNavigation);
  const workspaceStatuses = useWorkspaceStatusColumns();
  const { requestChat } = useChatRequests();
  const untilTakenOver = useRef<string | null>(null);
  /** The timeline beside the canvas, until the person closes it. */
  const [timeline, setTimeline] = useState(true);
  const timelineToggle = useRef<HTMLButtonElement>(null);
  const { entries: sources } = useSources();
  const headingId = useId();
  const [run, setRun] = useState<AutomationRunDetail | null>(null);
  const savingSlowly = useWaitingDelay(run?.chat_save?.kind === "waiting", id);
  /** The card whose panel is open; undefined until the run first loads. */
  const [selected, setSelected] = useState<string | null>();
  /** The Chat of an agent step, open in place of the run. */
  const [chat, setChat] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [review, setReview] = useState<{
    requestId: string;
    effects: AutomationConnectorEffect[];
  } | null>(null);
  const pendingRunAgain = useRef<string | null>(null);
  const runAgainButton = useRef<HTMLButtonElement>(null);
  /** What Stop or Run again last failed with, shown here until one works. */
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  /** The step that last finished or failed while this was open, for a screen reader. */
  const [ended, setEnded] = useState("");
  const last = useRef<AutomationRunDetail | null>(null);
  const reads = useRef({ started: 0, applied: 0 });
  /** The projects, read only when the run names one or its status, to say which. */
  const [projects, setProjects] = useState<Project[]>();
  const showRun = useCallback(
    (loaded: AutomationRunDetail) => {
      // Commands can reach the Workspace in a different order than they were sent.
      if (
        last.current &&
        runPhase(loaded.status) < runPhase(last.current.status)
      )
        return;
      // Said once: it changes only when a step that was running has ended.
      const said =
        last.current &&
        stepsEnded(last.current, loaded, agents, projects, workspaceStatuses);
      if (said) setEnded(said);
      last.current = loaded;
      setRun(loaded);
      // A working run opens on its running step, one that failed on why. Until a
      // run has either, there is no choice yet; later changes leave it alone.
      setSelected((current) => {
        if (current !== undefined) return current;
        const going = loaded.status === "queued" || loaded.status === "running";
        const opens = loaded.steps.find(
          (step) => step.status === (going ? "running" : "failed"),
        );
        return opens?.step_id ?? (going ? undefined : null);
      });
    },
    [agents, projects, workspaceStatuses],
  );
  const load = useCallback(
    (signal?: AbortSignal, reportFailure = true) => {
      const read = ++reads.current.started;
      const apply = () => {
        if (signal?.aborted || read <= reads.current.applied) return false;
        reads.current.applied = read;
        return true;
      };
      return automationsClient.run(id).then(
        (loaded) => {
          if (!apply()) return;
          onRead("run");
          showRun(loaded);
        },
        (reason: unknown) => {
          if (reportFailure && apply()) onRead("run", { reason });
        },
      );
    },
    [id, onRead, showRun],
  );
  const visible = useVisible();
  const version = useWorkspaceChange();
  useEffect(() => {
    if (!visible) return;
    // A single load on show also picks up any Workspace changes made while hidden.
    const read = new AbortController();
    void load(read.signal);
    return () => read.abort();
  }, [load, version, visible]);
  const running = run?.status === "running";
  useEffect(() => {
    // The live save state can move without any database changes to wake this view.
    if (!visible || !running || chat) return;
    const polling = new AbortController();
    let reading = false;
    const interval = window.setInterval(() => {
      if (reading) return;
      reading = true;
      void load(polling.signal, false).finally(() => {
        reading = false;
      });
    }, 1_000);
    return () => {
      polling.abort();
      window.clearInterval(interval);
    };
  }, [chat, load, running, visible]);
  const needsProjects = !!run && namesProject(run.definition);
  useEffect(() => {
    if (needsProjects)
      void reported("projects", client.listProjects(), onRead, setProjects);
  }, [needsProjects, onRead]);
  const ownedStep = run?.steps.find(
    (step) => step.chat_id === chat && step.chat_owned,
  );
  const harness =
    run && chat
      ? catalog.find((item) => item.id === chatHarness(run, chat, agents))
      : undefined;
  const defaultPermission = harness?.permissions.find(
    (choice) => choice.is_default,
  )?.semantics;
  const takeover =
    defaultPermission === "ask"
      ? ` and ${harness?.name} asks before edits`
      : defaultPermission === "own_settings"
        ? ` and ${harness?.name} uses your own approval settings`
        : "";

  useEffect(() => {
    if (
      !visible ||
      !chat ||
      untilTakenOver.current !== chat ||
      ownedStep ||
      run?.status !== "taken_over"
    )
      return;
    untilTakenOver.current = null;
    setChat(null);
    requestChat({ kind: "open", chatId: chat, retention: "active" });
  }, [chat, ownedStep, requestChat, run, visible]);

  const viewRun = () => {
    untilTakenOver.current = null;
    setChat(null);
    if (visible) void load();
  };
  if (chat)
    return (
      <ChatDetail
        key={chat}
        id={chat}
        crumb={<ReturnCrumb origin="Run" separator onReturn={viewRun} />}
        // The title the runner gives a run's Chat (`run_agent`), until it is read.
        title={
          run?.ticket
            ? `${run.definition.name}: ${run.ticket.reference} ${run.ticket.title}`
            : run?.definition.name
        }
        notice={
          ownedStep
            ? ({ chat, items }) => {
                if (chat.automation_ended_without_work) {
                  return items.length
                    ? "The agent never started, so there is no agent work to take over."
                    : "The agent never started, so this Chat is empty.";
                }
                const asks = takeover.replace(/^ and /, "");
                return (
                  <span className="auto-handoff">
                    <strong>Reply to take over. </strong>
                    The run ends and this conversation moves to Chats.
                    {asks && ` ${asks}.`}
                  </span>
                );
              }
            : run?.status === "taken_over" && (
                <TakenOverLine
                  automationName={automationName}
                  onViewRun={viewRun}
                />
              )
        }
        expanded={expanded}
        single={single}
        onExpand={onExpand}
        onReturn={viewRun}
        onClose={viewRun}
      />
    );

  const act = <T,>(
    what: string,
    action: Promise<T>,
    done: (result: T) => void,
  ) => {
    setBusy(true);
    void action
      .then(
        (result) => {
          setFailure(null);
          done(result);
        },
        (reason: unknown) => setFailure(describeFailure(reason, what)),
      )
      .finally(() => setBusy(false));
  };
  const runAgain = (
    requestId: string,
    reviewed?: AutomationConnectorEffect[],
  ) =>
    act(
      "run this Automation again",
      automationsClient.runAgain(id, requestId, reviewed),
      (again) => {
        pendingRunAgain.current = null;
        if ("connector_effects" in again) {
          setReview({
            requestId: crypto.randomUUID(),
            effects: again.connector_effects,
          });
        } else {
          setReview(null);
          onOpenRun(again.id);
        }
      },
    );
  const closeTimeline = () => {
    setTimeline(false);
    timelineToggle.current?.focus();
  };
  const select = (step: string | null) => {
    setSelected(step);
    setTimeline(true);
  };
  const openChat = (chatId: string) => {
    untilTakenOver.current = run?.steps.some(
      (step) => step.chat_id === chatId && step.chat_owned,
    )
      ? chatId
      : null;
    setChat(chatId);
  };
  const active = run?.status === "queued" || run?.status === "running";
  return (
    <section
      className="ticket-detail chat-pane run-view"
      data-management-pane="run"
      aria-labelledby={headingId}
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented) return;
        event.stopPropagation();
        onBack();
      }}
    >
      <div className="detail-header run-header">
        <div className="detail-title-group">
          <IconButton label="Back to runs" onClick={onBack}>
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
          <h2
            id={headingId}
            className="chat-head-title run-title"
            tabIndex={-1}
          >
            <span className="run-crumb">{automationName}</span>
            <span className="run-own-title">
              <span className="run-crumb-separator"> › </span>
              {run?.ticket ? run.ticket.reference : "Run"}
            </span>
          </h2>
        </div>
        <div className="detail-actions">
          {run && (
            <>
              <span className="run-status" role="status">
                <RunMark run={run} />
                {busy && active
                  ? "Stopping"
                  : savingSlowly
                    ? "Saving Chat history"
                    : runStatusText(run)}
              </span>
              {/* Answered here too, not only from its ticket's notice. */}
              {run.needs_you && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={busy}
                  onClick={() =>
                    act(
                      "dismiss the run",
                      automationsClient.dismissRun(id),
                      () => void load(),
                    )
                  }
                >
                  Dismiss
                </Button>
              )}
              {active ? (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={busy}
                  onClick={() =>
                    act(
                      "stop the run",
                      automationsClient.stopRun(id),
                      (loaded) => {
                        reads.current.applied = reads.current.started;
                        showRun(loaded);
                      },
                    )
                  }
                >
                  <DesktopIcon name="Square" />
                  Stop
                </Button>
              ) : !run.automation_id ? (
                // A step's start is made again from its ticket.
                run.ticket &&
                openTicket && (
                  <Button
                    variant={run.needs_you ? "default" : "outline"}
                    size="sm"
                    onClick={() => openTicket(run.ticket!.reference)}
                  >
                    Open {run.ticket.reference}
                  </Button>
                )
              ) : run.automation_deleted ? null : (
                <Button
                  ref={runAgainButton}
                  variant={run.needs_you ? "default" : "outline"}
                  size="sm"
                  disabled={busy}
                  onClick={() => {
                    pendingRunAgain.current ??= crypto.randomUUID();
                    runAgain(pendingRunAgain.current);
                  }}
                >
                  <DesktopIcon name="RotateCcw" />
                  Run again
                </Button>
              )}
            </>
          )}
          {run && (
            <IconButton
              ref={timelineToggle}
              label={timeline ? "Hide timeline" : "Show timeline"}
              aria-pressed={timeline}
              onClick={() => setTimeline((open) => !open)}
            >
              <DesktopIcon name="ListTree" />
            </IconButton>
          )}
          {expanded ? (
            <IconButton label="Show beside the list" onClick={onReturn}>
              <DesktopIcon name="Minimize2" />
            </IconButton>
          ) : (
            !single && (
              <IconButton label="Expand run" onClick={onExpand}>
                <DesktopIcon name="Maximize2" />
              </IconButton>
            )
          )}
          <IconButton label="Close run" onClick={onClose}>
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </div>
      {run?.automation_deleted && !active && (
        <p className="run-note">Its Automation was deleted.</p>
      )}
      {((failure && !review) || run?.chat_save?.kind === "failed") && (
        <div className="run-failure">
          {failure && !review && (
            <FailureAlert failure={failure} size="compact" />
          )}
          {run?.chat_save?.kind === "failed" && (
            <Alert size="compact" tone="error">
              <AlertDescription>
                Chat storage failed. {run.chat_save.detail}
              </AlertDescription>
            </Alert>
          )}
        </div>
      )}
      {/* A live region and no more: focus stays where the person left it. */}
      <p className="sr-only" aria-live="polite">
        {ended}
      </p>
      {run && (
        <div className="flow-body" data-panel={timeline ? undefined : "none"}>
          <RunCanvas
            run={run}
            agents={agents}
            projects={projects}
            workflow={workflow}
            only={conditionsLine(
              run.definition.conditions,
              projects ?? [],
              sources,
              workflow,
            )}
            selected={(timeline && selected) || null}
            onSelect={select}
          />
          {timeline && (
            <RunTimeline
              run={run}
              agents={agents}
              projects={projects}
              selected={selected ?? null}
              onSelect={(id) => {
                setSelected(id);
                focusCard(id);
              }}
              onOpenChat={openChat}
              onEditAgent={onEditAgent}
              onClose={closeTimeline}
            />
          )}
        </div>
      )}
      <RunAgainReview
        automationName={run?.definition.name.trim() || automationName}
        effects={review?.effects ?? null}
        busy={busy}
        onClose={() => setReview(null)}
        onRunAgain={() => review && runAgain(review.requestId, review.effects)}
        returnFocus={runAgainButton}
        failure={failure}
      />
    </section>
  );
}
