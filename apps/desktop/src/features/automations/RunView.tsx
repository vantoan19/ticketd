import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import { useSources } from "@/features/settings/sources/use-sources";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { MessageSquareText, Square } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Item } from "@/components/ui/item";
import { useGroupedListFocus } from "@/components/ui/use-grouped-list";
import { conditionsLine } from "@/features/automations/automation-text";
import { TRIGGER_ID } from "@/features/automations/canvas-layout";
import {
  automationsClient,
  reported,
  type ReportRead,
  stepPaths,
  type AutomationAgent,
  type AutomationRunDetail,
} from "@/features/automations/client";
import {
  CARD_ICONS,
  cardName,
  focusCard,
  stepCard,
  triggerCard,
} from "@/features/automations/flow-cards";
import { RunCanvas, StepMark } from "@/features/automations/RunCanvas";
import { RunMark } from "@/features/automations/RunsList";
import {
  everyStep,
  runStatusText,
  STEP_STATE_LABELS,
  stepStates,
} from "@/features/automations/runs-model";
import { StepPanel } from "@/features/automations/StepPanel";
import { TakenOverLine } from "@/features/automations/TakenOver";
import { ChatDetail } from "@/features/chats/ChatDetail";
import { duration } from "@/features/chats/model";
import { useChatFeature } from "@/features/chats/use-chats";
import { useWaitingDelay } from "@/lib/waiting";
import { client, type Project } from "@/lib/api/client";
import { useWorkspaceChange } from "@/lib/workspace-change";
import { useVisible } from "@/lib/workspace-reads";
import "./run-view.css";

const runPhase = (status: AutomationRunDetail["status"]) =>
  status === "queued" ? 0 : status === "running" ? 1 : 2;

const when = (timestamp: string) =>
  new Date(timestamp).toLocaleString("en-US", {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });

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
      return `${cardName(stepCard(step, agents))} ${ended}`;
    })
    .join(". ");
}

/** What the panel says about the selected card: the step's outcome, then the run. */
function RunPanel({
  run,
  agents,
  selected,
  onOpenChat,
  onClose,
}: {
  run: AutomationRunDetail;
  agents: AutomationAgent[];
  selected: string;
  onOpenChat: (chatId: string) => void;
  onClose: () => void;
}) {
  const step = everyStep(run.definition.steps).find(
    (item) => item.id === selected,
  );
  const card =
    selected === TRIGGER_ID
      ? triggerCard(run.definition.trigger)
      : step && stepCard(step, agents);
  if (!card) return null;
  const Icon = CARD_ICONS[card.icon];
  const reached = (id: string | undefined) =>
    run.steps.find((item) => item.step_id === id);
  const record = reached(selected);
  const state = stepStates(run).get(selected);
  const label = state && STEP_STATE_LABELS[state];
  const failurePath = step && stepPaths(step).on_failure;
  // A failure path with no steps on it leaves only the run's end to tell by.
  const handled =
    record?.status === "failed" &&
    failurePath &&
    (failurePath[0] ? reached(failurePath[0].id) : run.status === "completed");
  return (
    <StepPanel
      key={selected}
      title={card.kind}
      icon={<Icon size={16} aria-hidden />}
      onClose={onClose}
    >
      {state && (
        <div className="flow-panel-section">
          <p className="flow-card-status">
            <StepMark state={state} />
            {state === "failed" ? <strong>{label}</strong> : label}
          </p>
          {state === "not_run" && (
            <p className="flow-panel-note">This run did not reach this step.</p>
          )}
          {record?.reason && <p className="run-reason">{record.reason}</p>}
          {handled && (
            <p className="flow-panel-note">
              The run went on down this step’s failure path.
            </p>
          )}
          {record?.chat_id && (
            <Button
              variant="outline"
              size="sm"
              className="self-start"
              onClick={() => onOpenChat(record.chat_id ?? "")}
            >
              <MessageSquareText aria-hidden />
              Open Chat
            </Button>
          )}
        </div>
      )}
      <div className="flow-panel-section">
        <h4>This run</h4>
        <dl className="flow-panel-facts">
          <dt>Ticket</dt>
          <dd>
            {run.ticket ? (
              <>
                <span className="auto-ref">{run.ticket.reference}</span>{" "}
                {run.ticket.title}
              </>
            ) : (
              "No ticket"
            )}
          </dd>
          <dt>Started</dt>
          <dd>
            {run.started_at ? when(run.started_at) : "Not yet"}
            {run.definition.trigger?.kind === "tag_added" &&
              `, when ${run.definition.trigger.tag} was added`}
            {run.definition.trigger?.kind === "schedule" && ", on its schedule"}
            {run.definition.trigger?.kind === "by_hand" && ", by hand"}
          </dd>
          {run.started_at && run.ended_at && (
            <>
              <dt>Took</dt>
              <dd>
                {duration(
                  new Date(run.ended_at).getTime() -
                    new Date(run.started_at).getTime(),
                )}
              </dd>
            </>
          )}
        </dl>
      </div>
    </StepPanel>
  );
}

function RunTimeline({
  run,
  agents,
  selected,
  onSelect,
}: {
  run: AutomationRunDetail;
  agents: AutomationAgent[];
  selected: string | null;
  onSelect: (id: string, opener: HTMLButtonElement) => void;
}) {
  const timeline = useRef<HTMLOListElement>(null);
  const steps = new Map(
    everyStep(run.definition.steps).map((step) => [step.id, step]),
  );
  const entries = [
    { id: TRIGGER_ID, card: triggerCard(run.definition.trigger), record: null },
    ...run.steps.flatMap((record) => {
      const step = steps.get(record.step_id);
      return step
        ? [{ id: step.id, card: stepCard(step, agents), record }]
        : [];
    }),
  ];
  const focus = useGroupedListFocus(
    timeline,
    entries.map((entry) => entry.id),
    "list-move",
    selected ?? undefined,
  );
  return (
    <div className="run-timeline q-scroll">
      <h3 className="text-sm font-medium">Execution timeline</h3>
      <ol ref={timeline} aria-label="Execution timeline">
        {entries.map(({ id, card, record }) => (
          <li key={id}>
            <Item asChild variant="navigator">
              <button
                type="button"
                className="run-entry"
                aria-pressed={id === selected}
                data-open={id === selected || undefined}
                {...focus.item(id)}
                onClick={(event) => onSelect(id, event.currentTarget)}
              >
                <span>{cardName(card)}</span>
                {record && (
                  <span className="flow-card-status">
                    <StepMark state={record.status} />
                    {STEP_STATE_LABELS[record.status]}
                    {record.ended_at &&
                      record.started_at &&
                      ` · ${duration(Date.parse(record.ended_at) - Date.parse(record.started_at))}`}
                  </span>
                )}
              </button>
            </Item>
          </li>
        ))}
      </ol>
    </div>
  );
}

/**
 * One run on the read-only canvas. It follows the Workspace, so each step's
 * status changes as the run goes. A run in progress can be stopped; a finished
 * one can be run again, which makes a new run and opens it.
 */
export function RunView({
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
  onRead,
}: {
  id: string;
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
  /** How the reads this view makes by itself went. */
  onRead: ReportRead;
}) {
  const catalog = useHarnessCatalog();
  const { requestChat } = useChatFeature();
  const untilTakenOver = useRef<string | null>(null);
  const panelOpener = useRef<HTMLButtonElement | null>(null);
  const { entries: sources } = useSources();
  const headingId = useId();
  const [run, setRun] = useState<AutomationRunDetail | null>(null);
  const savingSlowly = useWaitingDelay(run?.chat_save?.kind === "waiting", id);
  /** The card whose panel is open; undefined until the run first loads. */
  const [selected, setSelected] = useState<string | null>();
  /** The Chat of an agent step, open in place of the run. */
  const [chat, setChat] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** What Stop or Run again last failed with, shown here until one works. */
  const [failure, setFailure] = useState("");
  /** The step that last finished or failed while this was open, for a screen reader. */
  const [ended, setEnded] = useState("");
  const last = useRef<AutomationRunDetail | null>(null);
  const reads = useRef({ started: 0, applied: 0 });
  const showRun = useCallback(
    (loaded: AutomationRunDetail) => {
      // Commands can reach the Workspace in a different order than they were sent.
      if (
        last.current &&
        runPhase(loaded.status) < runPhase(last.current.status)
      )
        return;
      // Said once: it changes only when a step that was running has ended.
      const said = last.current && stepsEnded(last.current, loaded, agents);
      if (said) setEnded(said);
      last.current = loaded;
      setRun(loaded);
      // A run that failed opens on why. Later changes leave the panel alone.
      setSelected((current) =>
        current === undefined
          ? (loaded.steps.find((step) => step.status === "failed")?.step_id ??
            null)
          : current,
      );
    },
    [agents],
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
  /** The projects, read only when a condition names one, to say which. */
  const [projects, setProjects] = useState<Project[]>([]);
  const namesProject =
    run?.definition.conditions.some((item) => item.kind === "project") ?? false;
  useEffect(() => {
    if (namesProject)
      void reported("projects", client.listProjects(), onRead, setProjects);
  }, [namesProject, onRead]);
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
                return `A run of ${automationName}. Reply to take it over; it moves to your Chats${takeover}.`;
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
          setFailure("");
          done(result);
        },
        (reason: unknown) =>
          setFailure(
            `${what} ${reason instanceof Error ? reason.message : String(reason)}`,
          ),
      )
      .finally(() => setBusy(false));
  };
  const closePanel = () => {
    const card = selected;
    setSelected(null);
    // Back to the card the panel was opened from.
    if (panelOpener.current?.isConnected) panelOpener.current.focus();
    else if (card) focusCard(card);
    panelOpener.current = null;
  };
  const active = run?.status === "queued" || run?.status === "running";
  const panel = run && selected && (
    <RunPanel
      run={run}
      agents={agents}
      selected={selected}
      onOpenChat={(chatId) => {
        untilTakenOver.current = run.steps.some(
          (step) => step.chat_id === chatId && step.chat_owned,
        )
          ? chatId
          : null;
        setChat(chatId);
      }}
      onClose={closePanel}
    />
  );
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
              {run?.ticket ? `Run on ${run.ticket.reference}` : "Run"}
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
                      "It could not be dismissed.",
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
                      "The run could not be stopped.",
                      automationsClient.stopRun(id),
                      (loaded) => {
                        reads.current.applied = reads.current.started;
                        showRun(loaded);
                      },
                    )
                  }
                >
                  <Square aria-hidden />
                  Stop
                </Button>
              ) : run.automation_deleted ? null : (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={busy}
                  onClick={() =>
                    act(
                      "It could not be run again.",
                      automationsClient.runAgain(id),
                      (again) => onOpenRun(again.id),
                    )
                  }
                >
                  <DesktopIcon name="RotateCcw" />
                  Run again
                </Button>
              )}
            </>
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
      {(failure || run?.chat_save?.kind === "failed") && (
        <div className="run-failure">
          <Alert size="compact" tone="error">
            <AlertDescription>
              {failure ||
                (run?.chat_save?.kind === "failed" &&
                  `Chat storage failed. ${run.chat_save.detail}`)}
            </AlertDescription>
          </Alert>
        </div>
      )}
      {/* A live region and no more: focus stays where the person left it. */}
      <p className="sr-only" aria-live="polite">
        {ended}
      </p>
      {run && (
        <div className="run-body">
          <RunCanvas
            run={run}
            agents={agents}
            only={conditionsLine(run.definition.conditions, projects, sources)}
            selected={(panel && selected) || null}
            onSelect={(step) => {
              panelOpener.current = null;
              setSelected(step);
            }}
          />
          <div className="run-history" data-inspecting={!!panel}>
            <RunTimeline
              run={run}
              agents={agents}
              selected={(panel && selected) || null}
              onSelect={(id, opener) => {
                panelOpener.current = opener;
                if (id === selected) {
                  opener
                    .closest(".run-history")
                    ?.querySelector<HTMLElement>(".flow-panel")
                    ?.focus();
                }
                setSelected(id);
              }}
            />
            {panel}
          </div>
        </div>
      )}
    </section>
  );
}
