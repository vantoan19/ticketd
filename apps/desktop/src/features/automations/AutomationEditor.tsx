import { useWorkspaceChange } from "@/lib/workspace-change";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import { useSources } from "@/features/settings/sources/use-sources";
import {
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  CircleStop,
  Clock,
  Copy,
  Pencil,
  Play,
  Trash2,
  Unlink,
} from "@/lib/icons";
import {
  Alert,
  AlertActions,
  AlertDescription,
  AlertTitle,
} from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureState } from "@/components/ui/failure-alert";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Switch } from "@/components/ui/switch";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import { AutomationHistory } from "@/features/agents/AutomationHistory";
import { AgentForm } from "@/features/automations/AgentForm";
import {
  TRIGGER_ID,
  type FlowList,
} from "@/features/automations/canvas-layout";
import {
  automationsClient,
  reported,
  type ReportRead,
  definitionOf,
  editSteps,
  stepPaths,
  type Automation,
  type AutomationAgent,
  type AutomationAgentSettings,
  type AutomationDefinition,
  type AutomationRun,
  type AutomationStep,
  type AutomationTrigger,
} from "@/features/automations/client";
import { conditionsLine } from "@/features/automations/automation-text";
import {
  CARD_ICONS,
  cardElement,
  focusCard,
  TRIGGER_KINDS,
  triggerCard,
} from "@/features/automations/flow-cards";
import {
  FlowCanvas,
  type StepChoice,
  type TriggerChoice,
} from "@/features/automations/FlowCanvas";
import {
  ChangeTicketFields,
  NotifyFields,
} from "@/features/automations/TicketStepFields";
import { IfFields } from "@/features/automations/IfFields";
import { everyStep } from "@/features/automations/runs-model";
import { RunsList } from "@/features/automations/RunsList";
import { RunView } from "@/features/automations/RunView";
import { RunAgentFields, StepPanel } from "@/features/automations/StepPanel";
import {
  ConditionRows,
  TriggerFields,
} from "@/features/automations/TriggerPanel";
import { client, type Project } from "@/lib/api/client";

/** Each trigger as it is when first chosen, before anything is set on it. */
const NEW_TRIGGERS: Record<TriggerChoice, AutomationTrigger> = {
  ticket_created: { kind: "ticket_created" },
  ticket_updated: { kind: "ticket_updated" },
  status_changed: { kind: "status_changed", to: null, from: null },
  ticket_type_changed: { kind: "ticket_type_changed", to: null },
  tag_added: { kind: "tag_added", tag: "" },
  tag_removed: { kind: "tag_removed", tag: "" },
  activity_created: { kind: "activity_created" },
  agent_assigned: { kind: "agent_assigned" },
  schedule: {
    kind: "schedule",
    schedule: { kind: "weekly", time: "09:00", weekdays: ["mon"] },
  },
  by_hand: { kind: "by_hand" },
};

/** The text fields of the editor: an edit made in one is still being typed. */
const TEXT_FIELD = "input, textarea, [contenteditable]";

const said = (reason: unknown) =>
  reason instanceof Error ? reason.message : String(reason);

/** What is left to finish, for the header: the trigger is not a step. */
function leftToFinish(problems: Automation["problems"]): string {
  const steps = problems.filter(
    (problem) => problem.step_id !== null && problem.step_id !== TRIGGER_ID,
  ).length;
  return [
    problems.some((problem) => problem.step_id === TRIGGER_ID) &&
      "Trigger unfinished",
    steps > 0 && (steps === 1 ? "1 step left" : `${steps} steps left`),
    // What the Automation as a whole needs, such as "Add a step".
    ...problems
      .filter((problem) => problem.step_id === null)
      .map((problem) => problem.message),
  ]
    .filter(Boolean)
    .join(" · ");
}

/**
 * The card above a step: the one before it on its path, or the step the path
 * leaves from (the trigger, for the first step).
 */
function cardBefore(steps: AutomationStep[], id: string): string {
  let before: string = TRIGGER_ID;
  editSteps(steps, (list, owner) => {
    const at = list.findIndex((step) => step.id === id);
    if (at >= 0) before = list[at - 1]?.id ?? owner?.step ?? TRIGGER_ID;
    return list;
  });
  return before;
}

type NewAgentOpening = {
  kind: "new";
  stepId: string;
  previousAgentId: string | null;
  settings?: AutomationAgentSettings;
  failure?: FailureDescription;
};

type AgentOpening = NewAgentOpening | { kind: "existing"; id: string };

/**
 * One Automation, edited in place. A choice (a menu, a switch, a step added or
 * removed) is saved as it is made. Text is saved as it is typed too, but as an
 * edit still in progress: the core holds back one that would switch the
 * Automation off, until the person leaves the field. Mount it with the
 * Automation's id as `key`. It keeps the definition being edited, takes what
 * the core derives (on or off, what is unfinished) from `automation`, and
 * takes a definition changed elsewhere unless that would lose an edit.
 */
export function AutomationEditor({
  workflow,
  automation,
  agents,
  expanded,
  single,
  needsYou = false,
  onExpand,
  onReturn,
  onClose,
  openRun,
  onOpenRun: setOpenRun,
  onEditAgent,
  onChange,
  onSetEnabled,
  onStopAndTurnOff,
  onDuplicate,
  onDelete,
  onCreateAgent,
  onSaveAgent,
  onDeleteAgent,
  onFail,
  onRead,
}: {
  workflow?: WorkflowSetup | undefined;
  automation: Automation;
  agents: AutomationAgent[];
  expanded: boolean;
  single: boolean;
  /** One of its runs ended needing the person and is not answered yet. */
  needsYou?: boolean;
  onExpand: () => void;
  onReturn: () => void;
  onClose: () => void;
  /** The run open in place of the Automation; closing it returns to the runs. */
  openRun: string | null;
  onOpenRun: (id: string | null) => void;
  /** Opens an agent in the Agents list, from the run its step failed in. */
  onEditAgent?: (id: string) => void;
  /**
   * Saves the definition and resolves to the Automation as it is then stored.
   * `typing` marks an edit still being made in a text field.
   */
  onChange: (
    definition: AutomationDefinition,
    typing: boolean,
  ) => Promise<Automation>;
  onSetEnabled: (enabled: boolean) => void;
  /** Off, with the runs in progress ended as Needs attention. */
  onStopAndTurnOff: () => void;
  /** Makes a copy, off, and opens it. */
  onDuplicate: () => void;
  onDelete: () => void;
  /** Creates the agent from the sheet's draft. */
  onCreateAgent: (
    settings: AutomationAgentSettings,
  ) => Promise<AutomationAgent>;
  /** Saves an agent and resolves to it as it is then stored. */
  onSaveAgent: (
    id: string,
    settings: AutomationAgentSettings,
  ) => Promise<AutomationAgent>;
  onDeleteAgent: (id: string) => void;
  onFail: (reason: unknown) => void;
  /** How the reads the editor and its views make by themselves went. */
  onRead: ReportRead;
}) {
  const { entries: sources } = useSources();
  const names = useMemo(
    () => ({ workflow, deletedStatuses: automation.deleted_statuses }),
    [workflow, automation.deleted_statuses],
  );
  const headingId = useId();
  const section = useRef<HTMLElement>(null);
  const [draft, setDraft] = useState(() => definitionOf(automation));
  /** The definition as the core last said it is stored, to tell a change made elsewhere. */
  const arrived = JSON.stringify(definitionOf(automation));
  const [stored, setStored] = useState(arrived);
  const [seen, setSeen] = useState(arrived);
  /** A typed edit the person has not left yet: it may not be stored. */
  const [typed, setTyped] = useState(false);
  /**
   * That typed edit, as last sent; null once a finished edit is sent. Leaving
   * the editor reads it, not the render's `draft`: a field that saves as it is
   * left saves first in the same event, and the render's draft is older.
   */
  const typedEdit = useRef<AutomationDefinition | null>(null);
  /** Saves sent and not yet answered. */
  const [saving, setSaving] = useState(0);
  const sends = useRef(0);
  /** Why the last save failed; the draft stays as it is until one works. */
  const [saveFailure, setSaveFailure] = useState<string | null>(null);
  /** What an edit left unfinished when it switched the Automation off. */
  const [switchedOff, setSwitchedOff] = useState<string | null>(null);
  // On again: that switch-off is over, and a later one is not this edit's doing.
  if (switchedOff !== null && automation.enabled) setSwitchedOff(null);
  /** A definition changed elsewhere while an edit here was not saved. */
  const [elsewhere, setElsewhere] = useState<AutomationDefinition | null>(null);
  if (arrived !== seen) {
    setSeen(arrived);
    // While a save is on its way, its answer says what is stored.
    if (saving === 0 && arrived !== stored) {
      const definition = definitionOf(automation);
      if (typed || saveFailure !== null) setElsewhere(definition);
      else {
        setStored(arrived);
        setDraft(definition);
      }
    }
  }
  /** The flow being edited, or what running it has done. A run returns to the runs. */
  const [view, setView] = useState<"steps" | "runs">(
    openRun ? "runs" : "steps",
  );
  /** The card whose panel is open: a step's id, or the trigger's. */
  const [selected, setSelected] = useState<string | null>(null);
  /** The name being typed in the Rename dialog; null while it is closed. */
  const [renaming, setRenaming] = useState<string | null>(null);
  /** Its runs in progress, while the person is asked to delete it. */
  const [deleting, setDeleting] = useState<AutomationRun[] | null>(null);
  const [deletingStep, setDeletingStep] = useState<string | null>(null);
  /**
   * The card a confirmation returns focus to as it closes: what opened it may
   * be gone, as the card of a step just deleted is.
   */
  const returnTo = useRef<HTMLElement | null>(null);
  const returnToCard = (id: string | null) => {
    returnTo.current = id ? cardElement(id) : null;
  };
  /** The step whose failure path, which has steps, is about to be removed. */
  const [removingPath, setRemovingPath] = useState<string | null>(null);
  /** The agent open over the editor, to set up or change. */
  const [agentOpen, setAgentOpen] = useState<AgentOpening | null>(null);
  const agentOpener = useRef<HTMLButtonElement>(null);
  const [creatingAgent, setCreatingAgent] = useState<NewAgentOpening | null>(
    null,
  );
  const waitingAgentSettings = useWaitingDelay(
    agentOpen?.kind === "new" &&
      !("settings" in agentOpen) &&
      !("failure" in agentOpen),
    agentOpen?.kind === "new" ? agentOpen.stepId : null,
  );
  const closeAgent = () =>
    setAgentOpen((current) => (current === agentOpen ? null : current));
  const assignCreatedAgent = useRef<
    ((opening: NewAgentOpening, id: string) => void) | null
  >(null);
  function openNewAgent(stepId: string, previousAgentId: string | null) {
    const opening: NewAgentOpening = { kind: "new", stepId, previousAgentId };
    setAgentOpen(opening);
    void automationsClient.agentDefaults().then(
      (settings) =>
        setAgentOpen((current) =>
          current === opening ? { ...opening, settings } : current,
        ),
      (reason: unknown) => {
        const failure = describeFailure(reason, "load agent settings");
        setAgentOpen((current) =>
          current === opening ? { ...opening, failure } : current,
        );
      },
    );
  }
  async function createAgent(
    opening: NewAgentOpening,
    settings: AutomationAgentSettings,
  ) {
    setCreatingAgent(opening);
    try {
      const agent = await onCreateAgent(settings);
      assignCreatedAgent.current?.(opening, agent.id);
      return agent;
    } finally {
      setCreatingAgent((current) => (current === opening ? null : current));
    }
  }
  /** The runs in progress, while the person is asked how to switch off. */
  const [turningOff, setTurningOff] = useState<AutomationRun[] | null>(null);
  const onSwitch = useRef<HTMLButtonElement>(null);
  /** For the project conditions: their names, and the ones to choose from. */
  const [projects, setProjects] = useState<Project[]>([]);
  const workspaceChange = useWorkspaceChange();
  useEffect(() => {
    let current = true;
    void reported(
      "projects",
      client.listProjects(),
      (...result) => {
        if (current) onRead(...result);
      },
      (next) => {
        if (current) setProjects(next);
      },
    );
    return () => {
      current = false;
    };
  }, [onRead, workspaceChange]);

  /** Its runs that are queued or running, as the core has them now. */
  const activeRuns = () =>
    automationsClient
      .runs(automation.id)
      .then((runs) =>
        runs.filter(
          (run) => run.status === "queued" || run.status === "running",
        ),
      );
  const setEnabled = (enabled: boolean) => {
    if (enabled) return onSetEnabled(true);
    // Stopping an agent is a decision: with a run in progress, ask first.
    activeRuns().then((active) => {
      if (active.length > 0) setTurningOff(active);
      else onSetEnabled(false);
    }, onFail);
  };

  const save = (next: AutomationDefinition, typing: boolean) => {
    const sent = ++sends.current;
    const wasOn = automation.enabled;
    typedEdit.current = typing ? next : null;
    setTyped(typing);
    setSaving((count) => count + 1);
    onChange(next, typing).then(
      (saved) => {
        setSaving((count) => count - 1);
        setStored(JSON.stringify(definitionOf(saved)));
        // Only the latest save says how things stand.
        if (sent !== sends.current) return;
        setSaveFailure(null);
        const needs = saved.problems[0]?.message;
        if (!typing && wasOn && !saved.enabled && needs) setSwitchedOff(needs);
      },
      (reason: unknown) => {
        setSaving((count) => count - 1);
        if (sent === sends.current) setSaveFailure(said(reason));
      },
    );
  };
  const change = (patch: Partial<AutomationDefinition>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    const focused = document.activeElement;
    // Typing: focus is in one of this editor's text fields.
    save(
      next,
      focused instanceof HTMLElement &&
        focused.matches(TEXT_FIELD) &&
        (section.current?.contains(focused) ?? false),
    );
  };
  /** The person left the field: what they typed is now the edit they made. */
  const commit = () => {
    if (typedEdit.current) save(typedEdit.current, false);
  };
  // Closing the editor mid-field leaves the field too.
  const commitOnClose = useEffectEvent(commit);
  useEffect(() => () => commitOnClose(), []);
  const changeStep = (id: string, patch: Partial<AutomationStep>) =>
    change({
      steps: editSteps(draft.steps, (list) =>
        list.map((step) =>
          step.id === id ? ({ ...step, ...patch } as AutomationStep) : step,
        ),
      ),
    });
  useLayoutEffect(() => {
    assignCreatedAgent.current = (opening, id) => {
      if (
        agentOpen !== opening ||
        selected !== opening.stepId ||
        openRun ||
        view !== "steps"
      )
        return;
      const step = everyStep(draft.steps).find(
        (item) => item.id === opening.stepId,
      );
      if (
        step?.kind !== "run_agent" ||
        step.agent_id !== opening.previousAgentId
      )
        return;
      // The Automation draft keeps this assignment for Retry if its write fails.
      changeStep(step.id, { agent_id: id });
    };
    return () => {
      assignCreatedAgent.current = null;
    };
  });
  /** Saves `steps` after some were taken out, with their paths. */
  const removeSteps = (steps: AutomationStep[]) => {
    change({ steps });
    // The open panel may be of a step that went.
    if (
      selected !== TRIGGER_ID &&
      !everyStep(steps).some((item) => item.id === selected)
    )
      setSelected(null);
  };
  const failurePath = (id: string | null) => {
    const owner = everyStep(draft.steps).find((item) => item.id === id);
    return (owner && stepPaths(owner).on_failure) ?? [];
  };
  const removeFailurePath = (id: string) =>
    removeSteps(
      editSteps(draft.steps, (list) =>
        list.map((item) =>
          item.id === id ? { ...item, on_failure: null } : item,
        ),
      ),
    );
  const setFailurePath = (id: string, on: boolean) => {
    if (on) changeStep(id, { on_failure: [] });
    // Steps go with the path, so ask first when it has any.
    else if (failurePath(id).length > 0) setRemovingPath(id);
    else removeFailurePath(id);
  };
  const chooseTrigger = (kind: TriggerChoice) => {
    // Choosing the kind it already has keeps what was set on it. The conditions
    // stay whatever is chosen: a trigger without a ticket does not ask them,
    // and they are there again when a ticket trigger is chosen back.
    if (draft.trigger?.kind !== kind) change({ trigger: NEW_TRIGGERS[kind] });
    setSelected(TRIGGER_ID);
  };
  const runNow = () =>
    // The run it queues is where the person looks next.
    automationsClient.runNow(automation.id).then(() => setView("runs"), onFail);
  const addStep = (index: number, kind: StepChoice, list?: FlowList) => {
    const id = crypto.randomUUID();
    const step = (after: AutomationStep[]): AutomationStep =>
      kind === "if"
        ? // Paths never rejoin, so nothing can follow an If: the steps that
          // came after this place go on down its Yes path.
          { id, kind, checks: [], yes: after, no: [] }
        : kind === "change_ticket"
          ? {
              id,
              kind,
              change: { action: "add_tag", tag: "" },
              on_failure: null,
            }
          : kind === "notify"
            ? {
                id,
                kind,
                text: "",
                // Without a ticket there is only the run to open.
                opens: automation.has_ticket ? "ticket" : "run",
                on_failure: null,
              }
            : {
                id,
                kind,
                agent_id: null,
                execution_folder: null,
                on_failure: null,
              };
    change({
      steps: editSteps(draft.steps, (steps, owner) => {
        if (owner?.step !== list?.step || owner?.path !== list?.path)
          return steps;
        const after = steps.slice(index);
        return [
          ...steps.slice(0, index),
          step(after),
          ...(kind === "if" ? [] : after),
        ];
      }),
    });
    setSelected(id);
  };
  const closePanel = () => {
    const card = selected;
    setSelected(null);
    // Back to the card the panel was opened from.
    if (card) focusCard(card);
  };

  const title = draft.name.trim() || "New Automation";
  if (openRun)
    return (
      <RunView
        workflow={workflow}
        key={openRun}
        id={openRun}
        automationName={title}
        agents={agents}
        expanded={expanded}
        single={single}
        onExpand={onExpand}
        onReturn={onReturn}
        onClose={onClose}
        onBack={() => setOpenRun(null)}
        onOpenRun={setOpenRun}
        onEditAgent={onEditAgent}
        onRead={onRead}
      />
    );
  const left = automation.problems.length;
  const removedSteps = everyStep(failurePath(removingPath)).length;
  const leftText = leftToFinish(automation.problems);
  const step = everyStep(draft.steps).find((item) => item.id === selected);
  const openAgent =
    agentOpen?.kind === "existing"
      ? agents.find((agent) => agent.id === agentOpen.id)
      : agentOpen?.settings;
  const trigger = draft.trigger;
  const TriggerIcon = CARD_ICONS[triggerCard(trigger).icon];
  const panel =
    selected === TRIGGER_ID && trigger && trigger.kind in NEW_TRIGGERS ? (
      <StepPanel
        key={selected}
        title={TRIGGER_KINDS[trigger.kind]}
        icon={<TriggerIcon size={16} aria-hidden />}
        onClose={closePanel}
      >
        <TriggerFields
          trigger={trigger}
          names={names}
          projects={projects}
          conditions={draft.conditions}
          onChange={(next) => change({ trigger: next })}
        />
        {automation.has_ticket && (
          <ConditionRows
            workflow={workflow}
            conditions={draft.conditions}
            projects={projects}
            onChange={(conditions) => change({ conditions })}
          />
        )}
      </StepPanel>
    ) : step?.kind === "run_agent" ? (
      <StepPanel
        key={step.id}
        title="Run agent"
        icon={<DesktopIcon name="Bot" />}
        onClose={closePanel}
        onDelete={() => setDeletingStep(step.id)}
      >
        <RunAgentFields
          agentId={step.agent_id}
          folder={step.execution_folder}
          agents={agents}
          projects={projects}
          onChange={(patch) => changeStep(step.id, patch)}
          onNewAgent={(opener) => {
            agentOpener.current = opener;
            openNewAgent(step.id, step.agent_id);
          }}
          onEditAgent={(id) => {
            agentOpener.current = null;
            setAgentOpen({ kind: "existing", id });
          }}
          onFail={onFail}
        />
        <div className="flow-panel-section auto-recovery">
          <span aria-hidden="true">Failure path</span>
          <Switch
            aria-label="Failure path"
            size="compact"
            aria-describedby={`${headingId}-failure-path`}
            checked={stepPaths(step).on_failure != null}
            onCheckedChange={(on) => setFailurePath(step.id, on)}
          />
          <p id={`${headingId}-failure-path`} className="flow-panel-note">
            {stepPaths(step).on_failure != null
              ? "Steps on this path run only if the agent step fails."
              : "A failure stops the run and asks for your attention."}
          </p>
        </div>
      </StepPanel>
    ) : step?.kind === "change_ticket" ? (
      <StepPanel
        key={step.id}
        title="Change ticket"
        icon={<DesktopIcon name="SquarePen" />}
        onClose={closePanel}
        onDelete={() => setDeletingStep(step.id)}
      >
        <ChangeTicketFields
          names={names}
          change={step.change ?? { action: "add_tag", tag: "" }}
          automationName={title}
          projects={projects}
          conditions={draft.conditions}
          onChange={(next) => changeStep(step.id, { change: next })}
        />
      </StepPanel>
    ) : step?.kind === "notify" ? (
      <StepPanel
        key={step.id}
        title="Notify me"
        icon={<DesktopIcon name="Bell" />}
        onClose={closePanel}
        onDelete={() => setDeletingStep(step.id)}
      >
        <NotifyFields
          text={step.text}
          opens={step.opens}
          automationName={title}
          // Either tag trigger fills "Tag from the event" with its tag.
          eventTag={
            draft.trigger?.kind === "tag_added" ||
            draft.trigger?.kind === "tag_removed"
              ? draft.trigger.tag
              : null
          }
          hasTicket={automation.has_ticket}
          onChange={(patch) => changeStep(step.id, patch)}
        />
      </StepPanel>
    ) : step?.kind === "if" ? (
      <StepPanel
        key={step.id}
        title="If"
        icon={<DesktopIcon name="Split" />}
        onClose={closePanel}
        onDelete={() => setDeletingStep(step.id)}
      >
        <IfFields
          names={names}
          checks={step.checks}
          projects={projects}
          conditions={draft.conditions}
          onChange={(checks) => changeStep(step.id, { checks })}
        />
      </StepPanel>
    ) : null;

  return (
    <section
      ref={section}
      className="ticket-detail chat-pane auto-editor"
      data-management-pane="automation"
      aria-labelledby={headingId}
      onBlur={commit}
    >
      <div className="detail-header">
        <div className="detail-title-group">
          {single && (
            <IconButton label="Back to Automations" onClick={onReturn}>
              <DesktopIcon name="ArrowLeft" />
            </IconButton>
          )}
          <h2 id={headingId} className="chat-head-title" tabIndex={-1}>
            {title}
          </h2>
          <SegmentedControl
            aria-label="Show"
            value={view}
            onValueChange={setView}
            options={[
              { value: "steps", label: "Steps" },
              {
                value: "runs",
                label: "Runs",
                ...(needsYou && { attention: "a run needs you" }),
              },
            ]}
          />
        </div>
        <div className="detail-actions">
          <AutomationHistory
            key={automation.id}
            automationId={automation.id}
            names={{
              agent: (id) =>
                agents.find((agent) => agent.id === id)?.name ?? id,
              projects,
              workflow,
            }}
          />
          {left > 0 && (
            <span id={`${headingId}-left`} className="auto-left">
              {leftText}
            </span>
          )}
          {trigger?.kind === "by_hand" ? (
            // Nothing starts it but the person, so there is nothing to switch on.
            <Button
              variant="outline"
              size="sm"
              className="mx-2"
              disabled={left > 0}
              {...(left > 0 && { "aria-describedby": `${headingId}-left` })}
              onClick={() => void runNow()}
            >
              Run now
            </Button>
          ) : (
            <label className="auto-on">
              <Switch
                aria-label="On for this desktop"
                size="compact"
                {...(left > 0 && { "aria-describedby": `${headingId}-left` })}
                ref={onSwitch}
                checked={automation.enabled}
                disabled={left > 0 && !automation.enabled}
                onCheckedChange={setEnabled}
              />
              {automation.enabled ? "On" : "Off"}
              <TurnOffMenu
                runs={turningOff}
                onClose={() => setTurningOff(null)}
                onReturnFocus={() => onSwitch.current?.focus()}
                onTurnOff={() => onSetEnabled(false)}
                onStopAndTurnOff={onStopAndTurnOff}
              />
            </label>
          )}
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <IconButton label="Automation actions">
                <DesktopIcon name="Ellipsis" />
              </IconButton>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" aria-label="Automation actions">
              <DropdownMenuItem onSelect={() => setRenaming(draft.name)}>
                <Pencil aria-hidden="true" />
                Rename…
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={onDuplicate}>
                <Copy aria-hidden="true" />
                Duplicate
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                // Deleting ends its runs in progress, so the dialog says so.
                onSelect={() => void activeRuns().then(setDeleting, onFail)}
              >
                <Trash2 aria-hidden="true" />
                Delete…
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          {expanded ? (
            <IconButton label="Show beside the list" onClick={onReturn}>
              <DesktopIcon name="Minimize2" />
            </IconButton>
          ) : (
            !single && (
              <IconButton label="Expand Automation" onClick={onExpand}>
                <DesktopIcon name="Maximize2" />
              </IconButton>
            )
          )}
          <IconButton label="Close Automation" onClick={onClose}>
            <DesktopIcon name="X" />
          </IconButton>
        </div>
      </div>
      {view === "runs" ? (
        <RunsList automation={automation} onOpen={setOpenRun} onRead={onRead} />
      ) : (
        <div className="flow-body" data-panel={panel ? undefined : "none"}>
          <FlowCanvas
            definition={draft}
            names={names}
            problems={automation.problems}
            agents={agents}
            projects={projects}
            selected={panel ? selected : null}
            hasTicket={automation.has_ticket}
            only={
              // Kept, but not asked, while nothing starts it from a ticket.
              automation.has_ticket
                ? conditionsLine(draft.conditions, projects, sources, workflow)
                : undefined
            }
            onSelect={setSelected}
            onChooseTrigger={chooseTrigger}
            onAddStep={addStep}
            onDeleteStep={setDeletingStep}
            onSetFailurePath={setFailurePath}
            notice={
              saveFailure !== null ? (
                <Alert tone="error">
                  <AlertTitle>Not saved</AlertTitle>
                  <AlertDescription>
                    Your last change is still here but was not saved.{" "}
                    {saveFailure}
                  </AlertDescription>
                  <AlertActions
                    trailing={
                      <Button size="sm" onClick={() => save(draft, false)}>
                        Retry
                      </Button>
                    }
                  />
                </Alert>
              ) : elsewhere ? (
                <Alert tone="attention">
                  <AlertTitle>Changed somewhere else</AlertTitle>
                  <AlertDescription>
                    This Automation was changed elsewhere while you were editing
                    it.
                  </AlertDescription>
                  <AlertActions
                    leading={
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => {
                          setStored(JSON.stringify(elsewhere));
                          setDraft(elsewhere);
                          typedEdit.current = null;
                          setTyped(false);
                          setSaveFailure(null);
                          setElsewhere(null);
                        }}
                      >
                        Use that version
                      </Button>
                    }
                    trailing={
                      <Button
                        size="sm"
                        onClick={() => {
                          setElsewhere(null);
                          save(draft, false);
                        }}
                      >
                        Keep mine
                      </Button>
                    }
                  />
                </Alert>
              ) : switchedOff !== null && !automation.enabled ? (
                <Alert role="status">
                  <AlertTitle>Switched off</AlertTitle>
                  {/* One short sentence: the canvas may be narrow beside the panel. */}
                  <AlertDescription>
                    {left > 0 ? `${switchedOff}.` : "It is finished now."}
                  </AlertDescription>
                  <AlertActions
                    trailing={
                      <Button
                        size="sm"
                        disabled={left > 0}
                        {...(left > 0 && {
                          "aria-describedby": `${headingId}-left`,
                        })}
                        onClick={() => onSetEnabled(true)}
                      >
                        Switch back on
                      </Button>
                    }
                  />
                </Alert>
              ) : (
                automation.arrived_off && (
                  <Alert role="status">
                    <AlertTitle>Off on this desktop</AlertTitle>
                    <AlertDescription>
                      Synced from your other desktop.
                    </AlertDescription>
                    <AlertActions
                      trailing={
                        <Button
                          size="sm"
                          disabled={left > 0}
                          {...(left > 0 && {
                            "aria-describedby": `${headingId}-left`,
                          })}
                          onClick={() => onSetEnabled(true)}
                        >
                          Turn on here
                        </Button>
                      }
                    />
                  </Alert>
                )
              )
            }
          />
          {panel}
        </div>
      )}
      <DialogShell
        open={renaming !== null}
        onOpenChange={(open) => !open && setRenaming(null)}
        title="Rename Automation"
        primaryLabel="Rename"
        blockedReason={renaming?.trim() ? null : "Give it a name."}
        size="sm"
        onSubmit={() => {
          change({ name: renaming?.trim() ?? "" });
          setRenaming(null);
        }}
      >
        <Input
          aria-label="Name"
          placeholder="e.g. Triage new tickets"
          // The core's AUTOMATION_NAME_LIMIT.
          maxLength={120}
          value={renaming ?? ""}
          onChange={(event) => setRenaming(event.target.value)}
        />
      </DialogShell>
      <DialogShell
        open={deleting !== null}
        onOpenChange={(open) => !open && setDeleting(null)}
        size="sm"
        title="Delete Automation?"
        primaryLabel="Delete"
        primaryIcon={<Trash2 />}
        primaryVariant="destructive"
        blockedReason={null}
        onSubmit={() => {
          setDeleting(null);
          onDelete();
        }}
      >
        <p className="chat-dialog-text">
          {title} is removed and will no longer run.{" "}
          {deleting?.length === 1
            ? `The run ${deleting[0]?.ticket ? `on ${deleting[0].ticket.reference}` : "in progress"} is ended now. `
            : deleting && deleting.length > 1
              ? `Its ${deleting.length} runs in progress are ended now. `
              : ""}
          This cannot be undone.
        </p>
      </DialogShell>
      <DialogShell
        open={deletingStep !== null}
        onOpenChange={(open) => {
          if (open) return;
          returnToCard(deletingStep);
          setDeletingStep(null);
        }}
        size="sm"
        title="Delete step?"
        primaryLabel="Delete"
        primaryIcon={<Trash2 />}
        primaryVariant="destructive"
        blockedReason={null}
        returnFocus={returnTo}
        onSubmit={() => {
          if (deletingStep) returnToCard(cardBefore(draft.steps, deletingStep));
          removeSteps(
            editSteps(draft.steps, (list) =>
              list.filter((item) => item.id !== deletingStep),
            ),
          );
          setDeletingStep(null);
        }}
      >
        <p className="chat-dialog-text">
          The step is removed from {title}, with anything on its paths.
        </p>
      </DialogShell>
      <DialogShell
        open={removingPath !== null}
        onOpenChange={(open) => {
          if (open) return;
          returnToCard(removingPath);
          setRemovingPath(null);
        }}
        size="sm"
        title="Remove failure path?"
        primaryLabel="Remove"
        primaryIcon={<Unlink />}
        primaryVariant="destructive"
        blockedReason={null}
        returnFocus={returnTo}
        onSubmit={() => {
          returnToCard(removingPath);
          if (removingPath) removeFailurePath(removingPath);
          setRemovingPath(null);
        }}
      >
        <p className="chat-dialog-text">
          {/* Every step goes with it, those on its steps' own paths too. */}
          {removedSteps === 1
            ? "The step on it is removed"
            : `The ${removedSteps} steps on it are removed`}{" "}
          from {title}. If the step fails after that, the run needs attention.
        </p>
      </DialogShell>
      <Sheet
        open={agentOpen?.kind === "new" || openAgent !== undefined}
        onOpenChange={(open) => {
          if (!open && creatingAgent !== agentOpen) closeAgent();
        }}
      >
        <SheetContent
          showCloseButton={!openAgent}
          returnFocus={agentOpener}
          className="w-full sm:max-w-180"
          aria-describedby={undefined}
        >
          <SheetTitle className="sr-only">Agent</SheetTitle>
          {agentOpen && openAgent ? (
            <AgentForm
              key={agentOpen.kind === "existing" ? agentOpen.id : "new"}
              agent={openAgent}
              expanded={false}
              single={false}
              presentation="sheet"
              isNew={agentOpen.kind === "new"}
              onReturn={closeAgent}
              onClose={closeAgent}
              onSave={(settings) =>
                agentOpen.kind === "existing"
                  ? onSaveAgent(agentOpen.id, settings)
                  : createAgent(agentOpen, settings)
              }
              onDelete={() => {
                if (agentOpen.kind === "existing") {
                  closeAgent();
                  onDeleteAgent(agentOpen.id);
                }
              }}
            />
          ) : agentOpen?.kind === "new" ? (
            agentOpen.failure ? (
              <FailureState
                failure={agentOpen.failure}
                onRetry={() =>
                  openNewAgent(agentOpen.stepId, agentOpen.previousAgentId)
                }
              />
            ) : (
              <WaitingGate when={waitingAgentSettings}>
                <p className="p-6" role="status">
                  Loading agent settings…
                </p>
              </WaitingGate>
            )
          ) : null}
        </SheetContent>
      </Sheet>
    </section>
  );
}

/**
 * Asked when an Automation is switched off with runs in progress. It opens
 * under the switch; closing it any other way than by a choice keeps the
 * Automation on.
 */
function TurnOffMenu({
  runs,
  onClose,
  onReturnFocus,
  onTurnOff,
  onStopAndTurnOff,
}: {
  /** The runs in progress; null while nothing is asked. */
  runs: AutomationRun[] | null;
  onClose: () => void;
  onReturnFocus: () => void;
  onTurnOff: () => void;
  onStopAndTurnOff: () => void;
}) {
  const one = runs?.length === 1;
  const reference = one ? runs[0]?.ticket?.reference : undefined;
  return (
    <DropdownMenu
      open={runs !== null}
      onOpenChange={(open) => !open && onClose()}
    >
      {/* The switch opens the menu; this only gives it a place. */}
      <DropdownMenuTrigger asChild>
        <span className="auto-on-anchor" aria-hidden />
      </DropdownMenuTrigger>
      <DropdownMenuContent
        // Toward the window's middle, not out past its edge.
        align="end"
        // The anchor has no name to lend the menu.
        aria-labelledby={undefined}
        aria-label="Turn off"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          onReturnFocus();
        }}
      >
        <DropdownMenuLabel>
          {one
            ? "A run is in progress"
            : `${runs?.length ?? 0} runs are in progress`}
        </DropdownMenuLabel>
        <DropdownMenuItem
          className="items-start whitespace-normal"
          onSelect={onTurnOff}
        >
          <Clock aria-hidden="true" className="mt-0.5" />
          <span className="flow-menu-item-text">
            <span>
              {one
                ? "Turn off after it finishes"
                : "Turn off after they finish"}
            </span>
            <small>
              {one
                ? `The run${reference ? ` on ${reference}` : ""} completes; no new runs start`
                : "The runs complete; no new runs start"}
            </small>
          </span>
        </DropdownMenuItem>
        <DropdownMenuItem>
          <Play aria-hidden="true" />
          Keep it on
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          className="items-start whitespace-normal"
          variant="destructive"
          onSelect={onStopAndTurnOff}
        >
          <CircleStop aria-hidden="true" className="mt-0.5" />
          <span className="flow-menu-item-text">
            <span>
              {one ? "Stop it and turn off" : "Stop them and turn off"}
            </span>
            <small>
              {one
                ? "The run ends now as Needs attention"
                : "The runs end now as Needs attention"}
            </small>
          </span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
