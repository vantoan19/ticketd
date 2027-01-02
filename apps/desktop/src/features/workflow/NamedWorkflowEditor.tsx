import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { StepPanel } from "@/features/automations/StepPanel";
import { useAgentsQuestions } from "@/features/templates/api";
import { LetAgentsStartRow } from "@/features/templates/LetAgentsStart";
import type { Project } from "@/lib/api/client";
import type { TicketType } from "@/lib/api/ticket-types";
import type {
  Workflow,
  WorkflowStepEntries,
} from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import type { TicketStatus } from "@/lib/statuses";
import { StepOutcomes } from "./StepOutcomes";
import { ColorIcon, StepSettings } from "./StepPanels";
import { StepWhoSettings } from "./StepWhoSettings";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { PanelStarts, StatusStarts } from "./Starts";
import { WorkflowGraph } from "./WorkflowGraph";
import { WorkflowFocus } from "./WorkflowFocus";
import { WorkflowStepOwner } from "./WorkflowStepOwner";
import { useStepAutomations } from "./step-starts";
import { useStepSwitch } from "./use-step-switch";
import { WorkflowTrace } from "./WorkflowTrace";
import { MIN_GRAPH_ZOOM, workflowGraphLayout } from "./workflow-graph-layout";
import {
  incomingHolder,
  outcomeLabel,
  outcomeLinks,
  type WorkflowRoutes,
} from "./workflow-routes";
import { WorkflowColumn } from "./WorkflowColumn";
import { moved } from "./drag";
import { startsAt } from "./starts-at";
import type { Step } from "./steps";

import { useGraphPane } from "./use-graph-pane";
import { useStartActions, useStarts } from "./use-starts";
import type { useWorkflowChange } from "./use-workflow-change";

export type WorkflowEditorView = "graph" | "focus" | "list" | "board";

const KINDS: TicketStatus[] = [
  "Todo",
  "In progress",
  "In review",
  "Done",
  "Canceled",
];

export function NamedWorkflowEditor({
  workflow,
  projects,
  counts,
  countScope,
  countProject = workflow.project_id,
  scopePending = false,
  view,
  routes,
  exampleType,
  onGraphFit,
  trial,
  setTrial,
  tryButton,
  initiallyOpen,
  adding,
  onAdding,
  operation,
}: {
  workflow: Workflow;
  projects: readonly Project[];
  counts?: Readonly<Record<string, number>> | undefined;
  countScope?: string | undefined;
  countProject?: string | null;
  scopePending?: boolean;
  view: WorkflowEditorView;
  routes: WorkflowRoutes;
  exampleType?: TicketType | undefined;
  onGraphFit: (fits: boolean) => void;
  trial: { step?: string } | null;
  setTrial: (trial: { step?: string } | null) => void;
  tryButton: React.RefObject<HTMLButtonElement | null>;
  initiallyOpen?: string | undefined;
  adding: boolean;
  onAdding: (adding: boolean) => void;
  operation: ReturnType<typeof useWorkflowChange>;
}) {
  const reviewsOnce = useWorkflowSetup().value?.plans_review_once;
  // A template's step still says what it asks for, so the yes is still to be given.
  const questions = useAgentsQuestions().value;
  const waits =
    workflow.steps.some(({ who }) => who?.kind === "agent" && who.asks_for) &&
    questions?.some(({ workflow_id }) => workflow_id === workflow.id);
  const stepStarts = useStepAutomations().value;
  const switching = useStepSwitch();
  const [selected, setSelected] = useState<string | null>(
    initiallyOpen ?? null,
  );
  const [panelOpen, setPanelOpen] = useState(initiallyOpen !== undefined);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [outcome, setOutcome] = useState<{ id: string }>();
  const [insertAt, setInsertAt] = useState<number>();
  const [dragging, setDragging] = useState<number | null>(null);
  const { canvas, paneWidth, paneHeight } = useGraphPane();
  const measureEditor = useCallback((element: HTMLDivElement | null) => {
    if (!element) return;
    const page = element.closest(".settings-page");
    const header = element
      .closest(".settings-shell")
      ?.querySelector(".settings-panel-bar");
    const update = () => {
      const bottom = page?.getBoundingClientRect().bottom ?? window.innerHeight;
      element.style.setProperty(
        "--wf-editor-height",
        `${bottom - element.getBoundingClientRect().top}px`,
      );
    };
    update();
    const observer = new ResizeObserver(update);
    if (page) observer.observe(page);
    if (header) observer.observe(header);
    window.addEventListener("resize", update);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", update);
    };
  }, []);
  const outcomeOpener = useRef<HTMLButtonElement>(null);
  const insertButton = useRef<HTMLButtonElement>(null);
  const [draft, setDraft] = useState<{ id: string; name: string }>();
  const [newName, setNewName] = useState("");
  const [newKind, setNewKind] = useState<TicketStatus>(
    workflow.steps.length ? "In progress" : "Todo",
  );
  const [said, setSaid] = useState("");
  const focusName = useRef(false);
  const nameInput = useRef<HTMLInputElement>(null);
  const cards = useRef(new Map<string, HTMLButtonElement>());
  const addButton = useRef<HTMLButtonElement>(null);
  const { automations, agents } = useStarts();
  const actions = useStartActions({ projectId: workflow.project_id });
  const sharing = projects
    .filter(({ status_source }) => status_source === "workspace")
    .map(({ id }) => id);
  const projectNames = new Map(projects.map(({ id, name }) => [id, name]));
  const steps: Step[] = workflow.steps.map((step) => ({
    ...step,
    key: step.id,
    tickets: counts?.[step.id] ?? 0,
  }));
  const item = steps.find(({ key }) => key === selected);
  const automaticHere =
    stepStarts?.filter(({ workflow_id }) => workflow_id === workflow.id) ?? [];
  const off = new Set(
    automaticHere.filter(({ on }) => !on).map(({ step_id }) => step_id),
  );
  const startStep = workflow.steps.find((step) => step.start);
  const start = startStep?.id;
  const shownStep = trial ? (trial.step ?? start) : selected;
  const focused =
    steps.find(({ key }) => key === shownStep) ??
    item ??
    steps.find(({ key }) => key === start) ??
    steps[0];
  const layout = workflowGraphLayout(steps, routes);
  const openItem = panelOpen && !trial ? item : undefined;

  useEffect(() => {
    if (paneWidth > 0 && !openItem && !trial)
      onGraphFit(
        layout.width * MIN_GRAPH_ZOOM <= paneWidth &&
          (paneHeight <= 56 ||
            layout.height * MIN_GRAPH_ZOOM <= paneHeight - 56),
      );
  }, [
    layout.height,
    layout.width,
    onGraphFit,
    openItem,
    paneHeight,
    paneWidth,
    trial,
  ]);

  useEffect(() => {
    if (selected)
      cards.current
        .get(selected)
        ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [panelOpen, selected, trial]);

  useEffect(() => {
    if (!focusName.current || !detailsOpen || !panelOpen || trial) return;
    focusName.current = false;
    nameInput.current?.focus();
  }, [detailsOpen, panelOpen, selected, trial]);

  function place(step: Step) {
    return {
      id: step.id,
      kind: step.kind,
      projectId: workflow.project_id,
      ...(workflow.project_id === null && { sharingProjectIds: sharing }),
    };
  }

  function closePanel() {
    const opener = selected ? cards.current.get(selected) : null;
    const route = outcomeOpener.current;
    setPanelOpen(false);
    setDetailsOpen(false);
    setOutcome(undefined);
    outcomeOpener.current = null;
    if (view !== "focus") setSelected(null);
    (route?.isConnected ? route : (opener ?? addButton.current))?.focus({
      preventScroll: true,
    });
  }

  function patch(step: Step, entries: WorkflowStepEntries, saved?: () => void) {
    void operation.apply({
      request: {
        changes: [
          { kind: "save_step", workflow: workflow.id, id: step.key, entries },
        ],
      },
      title: `Change ${step.name}?`,
      label: "Apply change",
      message: `Updated ${step.name}`,
      onApplied: () => {
        saved?.();
        if (entries.name)
          setDraft((previous) =>
            previous?.id === step.key && previous.name.trim() === entries.name
              ? undefined
              : previous,
          );
      },
    });
  }

  function remove(step: Step) {
    if (
      step.kind === "Done" &&
      steps.filter(({ kind }) => kind === "Done").length === 1
    )
      return;
    void operation.apply({
      request: { changes: [{ kind: "delete_step", id: step.key }] },
      title: `Delete ${step.name}?`,
      label: "Delete step",
      message: `Deleted ${step.name}`,
      destructive: true,
      onApplied: () => {
        const index = steps.findIndex(({ key }) => key === step.key);
        const neighbor = steps[index + 1] ?? steps[index - 1];
        setSelected(null);
        (
          (neighbor && cards.current.get(neighbor.key)) ||
          addButton.current
        )?.focus({ preventScroll: true });
      },
    });
  }

  function saveNewStep() {
    const name = newName.trim();
    if (!name) return;
    const id = crypto.randomUUID();
    void operation.apply({
      request: {
        changes: [
          {
            kind: "save_step",
            workflow: workflow.id,
            id,
            entries: {
              name,
              kind: newKind,
              color: "neutral",
              ...(!start &&
                newKind !== "Done" &&
                newKind !== "Canceled" && { start: true }),
            },
          },
          ...(insertAt !== undefined && insertAt < steps.length
            ? [
                {
                  kind: "order_steps" as const,
                  workflow: workflow.id,
                  steps: [
                    ...steps.slice(0, insertAt).map(({ key }) => key),
                    id,
                    ...steps.slice(insertAt).map(({ key }) => key),
                  ],
                },
              ]
            : []),
        ],
      },
      title: `Add ${name}?`,
      label: "Add step",
      message: `Added ${name}`,
      onApplied: (setup) => {
        closeAdding();
        setPanelOpen(true);
        setSelected(
          setup.workflows
            .find(({ id }) => id === workflow.id)
            ?.steps.find((step) => step.id === id)?.id ?? null,
        );
      },
    });
  }

  const sameKind = item ? steps.filter(({ kind }) => kind === item.kind) : [];
  function closeAdding() {
    setNewName("");
    setInsertAt(undefined);
    setNewKind(workflow.steps.length ? "In progress" : "Todo");
    onAdding(false);
  }
  const panelAutomations = item && startsAt(automations, place(item));

  function openStep(step: Step, rename = false) {
    setTrial(null);
    const sameOpenStep = panelOpen && selected === step.key;
    if (rename && sameOpenStep && detailsOpen) {
      nameInput.current?.focus();
    } else {
      focusName.current = rename;
      if (rename || !sameOpenStep) setDetailsOpen(rename);
    }
    setPanelOpen(true);
    setSelected(step.key);
  }

  function editOutcome(step: Step, id: string, opener: HTMLButtonElement) {
    outcomeOpener.current = opener;
    setOutcome({ id });
    openStep(step);
  }

  function insert(index: number, opener: HTMLButtonElement) {
    insertButton.current = opener;
    setInsertAt(index);
    onAdding(true);
  }

  function move(from: number, to: number) {
    const step = steps[from];
    if (!step || to < 0 || to >= steps.length || from === to || operation.busy)
      return;
    void operation.apply({
      request: {
        changes: [
          {
            kind: "order_steps",
            workflow: workflow.id,
            steps: moved(steps, from, to).map(({ key }) => key),
          },
        ],
      },
      title: `Move ${step.name}?`,
      label: "Move step",
      message: `Moved ${step.name}`,
      onApplied: () => {
        setSaid(`${step.name}, step ${to + 1} of ${steps.length}`);
        cards.current.get(step.key)?.focus();
      },
    });
  }

  function stepCard(step: Step, index: number) {
    return (
      <button
        type="button"
        className="wf-card"
        ref={(button) => {
          if (button) cards.current.set(step.key, button);
          else cards.current.delete(step.key);
        }}
        aria-pressed={!trial && selected === step.key}
        aria-current={trial && shownStep === step.key ? "step" : undefined}
        aria-label={`${step.name}, ${step.kind}, ${plural(step.tickets, "ticket")}`}
        onClick={(event) =>
          openStep(
            step,
            !!(event.target as HTMLElement).closest("[data-step-name]"),
          )
        }
        onKeyDown={(event) => {
          if (event.key === "F2") {
            event.preventDefault();
            openStep(step, true);
            return;
          }
          if (event.key === "Delete") {
            event.preventDefault();
            remove(step);
            return;
          }
          if (
            !event.altKey ||
            !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(
              event.key,
            )
          )
            return;
          event.preventDefault();
          event.stopPropagation();
          move(
            index,
            index +
              (event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 1),
          );
        }}
      >
        {view === "graph" ? (
          <>
            <span className="wf-card-kind wf-graph-title">
              <ColorIcon item={step} />
              <span className="wf-card-name" data-step-name="">
                {step.name}
              </span>
              {step.key === start && (
                <span className="wf-graph-start">Start</span>
              )}
              <span className="wf-count">{step.tickets}</span>
            </span>
            <WorkflowStepOwner
              kind={step.kind}
              who={step.who}
              agents={agents}
              holder={incomingHolder(step, steps, routes)}
              off={off.has(step.key)}
            />
          </>
        ) : (
          <>
            <span className="wf-card-kind">
              <ColorIcon item={step} />
              <span>
                {step.kind}
                {step.key === start && " · Start"}
              </span>
              <span className="wf-count">{step.tickets}</span>
            </span>
            <span className="wf-card-name" data-step-name="">
              {step.name}
            </span>
          </>
        )}
      </button>
    );
  }

  return (
    <div
      ref={measureEditor}
      className="auto-editor wf-settings-status-flow wf-named-editor"
    >
      <div className="wf-named-overview">
        {workflow.about && <p>{workflow.about}</p>}
        {countScope && <p>Counts show tickets in {countScope}.</p>}
        <Button
          ref={addButton}
          size="sm"
          variant="outline"
          disabled={operation.busy}
          onClick={(event) => insert(steps.length, event.currentTarget)}
        >
          <DesktopIcon name="Plus" size={14} /> Add step
        </Button>
      </div>
      {waits && (
        <div className="wf-agents-wait">
          <LetAgentsStartRow workflows={[workflow.id]} />
        </div>
      )}
      {!waits &&
        automaticHere.length > 0 &&
        off.size === automaticHere.length && (
          <div className="wf-none-starts">
            <span>No Agent starts by itself here.</span>
            <Button
              size="sm"
              variant="outline"
              busy={switching.busy}
              onClick={() => switching.set(automaticHere, true, { ask: true })}
            >
              Switch them on…
            </Button>
          </div>
        )}
      {switching.question}
      <div
        className="flow-body"
        data-panel={openItem || trial ? undefined : "none"}
        data-trial={trial ? true : undefined}
        data-step-inspector={openItem ? "" : undefined}
      >
        <div ref={canvas} className="wf-canvas q-scroll">
          {view === "graph" ? (
            <WorkflowGraph
              name={workflow.name}
              steps={steps}
              layout={layout}
              paneWidth={paneWidth}
              paneHeight={paneHeight}
              activeStep={shownStep ?? undefined}
              busy={operation.busy}
              card={stepCard}
              onInsert={insert}
              onMove={move}
              onOutcome={editOutcome}
            />
          ) : view === "focus" && focused ? (
            <WorkflowFocus
              item={focused}
              steps={steps}
              routes={routes}
              agents={agents}
              project={countProject}
              projectNames={projectNames}
              onSelect={(step) => {
                setSelected(step.key);
                setOutcome(undefined);
              }}
              onEdit={() => openStep(focused)}
              onOutcome={editOutcome}
            />
          ) : (
            <ol
              className="wf-flow"
              data-view={view}
              aria-label={`Steps of ${workflow.name}`}
              style={{ "--wf-steps": steps.length } as CSSProperties}
            >
              {steps.map((step, index) => (
                <li
                  key={step.key}
                  className="wf-step"
                  data-selected={selected === step.key || undefined}
                  draggable={!operation.busy}
                  onDragStart={(event) => {
                    event.dataTransfer.effectAllowed = "move";
                    event.dataTransfer.setData("text/plain", step.key);
                    setDragging(index);
                  }}
                  onDragEnd={() => setDragging(null)}
                  onDragOver={(event) => {
                    if (dragging !== null && dragging !== index)
                      event.preventDefault();
                  }}
                  onDrop={(event) => {
                    event.preventDefault();
                    if (dragging !== null) move(dragging, index);
                    setDragging(null);
                  }}
                >
                  <div className="wf-shift">
                    {index > 0 && (
                      <span className="wf-line" aria-hidden="true" />
                    )}
                    {stepCard(step, index)}
                    {view === "list" && (
                      <ul className="wf-outcome-summary">
                        {outcomeLinks(step, routes).map(
                          ({ id, name, route }) => (
                            <li key={id}>
                              <Button
                                variant="ghost"
                                size="sm"
                                aria-label={outcomeLabel(name, route?.to.name)}
                                onClick={(event) =>
                                  editOutcome(step, id, event.currentTarget)
                                }
                              >
                                {name}
                                <DesktopIcon name="ArrowRight" size={14} />
                                {route?.to.name ?? "Destination unavailable"}
                              </Button>
                            </li>
                          ),
                        )}
                      </ul>
                    )}
                    <StatusStarts
                      name={step.name}
                      agents={agents}
                      automations={startsAt(automations, place(step))}
                      onAdd={(does) => void actions.add(place(step), does)}
                    />
                    {view === "board" && (
                      <WorkflowColumn
                        project={countProject}
                        projectNameById={projectNames}
                        step={step}
                        arriving={null}
                        gone={false}
                        glide={0}
                        accessible
                      />
                    )}
                  </div>
                </li>
              ))}
            </ol>
          )}
          <p className="sr-only" role="status">
            {said}
          </p>
        </div>
        {trial && startStep && (
          <WorkflowTrace
            key={startStep.id}
            name={workflow.name}
            start={startStep}
            routes={routes}
            steps={workflow.steps}
            agents={agents}
            type={exampleType}
            onStep={(step) => setTrial({ step })}
            onClose={() => {
              setTrial(null);
              tryButton.current?.focus();
            }}
          />
        )}
        {openItem && item && (
          <StepPanel
            key={item.key}
            title={item.name}
            icon={<ColorIcon item={item} />}
            onClose={closePanel}
            onDelete={() => remove(item)}
          >
            <div className="wf-step-inspector-body q-scroll">
              <StepSettings
                project={workflow.name}
                item={item}
                disclosure={{
                  open: detailsOpen,
                  onOpenChange: setDetailsOpen,
                  nameInput,
                }}
                name={draft?.id === item.key ? draft.name : item.name}
                refused={null}
                twins={sameKind.length > 1}
                isDefault={item.default}
                needed={item.kind === "Done" && sameKind.length === 1}
                onName={(name) => setDraft({ id: item.key, name })}
                onNamed={() => {
                  if (draft?.id !== item.key) return;
                  const name = draft.name.trim();
                  if (name && name !== item.name) patch(item, { name });
                }}
                onRevert={
                  draft?.id === item.key ? () => setDraft(undefined) : undefined
                }
                onChange={(entries) => patch(item, entries)}
                onDelete={() => remove(item)}
                about={{
                  value: item.about ?? "",
                  onSave: (about) => patch(item, { about }),
                }}
                who={
                  <StepWhoSettings
                    key={item.key}
                    step={item}
                    busy={operation.busy}
                    project={projects.find(({ id }) => id === countProject)}
                    save={(entries, saved) => patch(item, entries, saved)}
                  />
                }
                outcomes={
                  <StepOutcomes
                    reviewsOnce={reviewsOnce}
                    item={item}
                    steps={steps}
                    busy={operation.busy}
                    focusOutcome={outcome}
                    save={(entries, saved) => patch(item, entries, saved)}
                  />
                }
                starts={
                  <>
                    {item.kind !== "Done" && item.kind !== "Canceled" && (
                      <label className="flow-panel-section wf-switch">
                        <span>New tickets start here</span>
                        <Switch
                          size="compact"
                          checked={item.key === start}
                          disabled={item.key === start || operation.busy}
                          onCheckedChange={() => patch(item, { start: true })}
                        />
                      </label>
                    )}
                    <PanelStarts
                      name={item.name}
                      automations={panelAutomations || []}
                      agents={agents}
                      onAdd={(does) => void actions.add(place(item), does)}
                      onSwitch={(automation, on) =>
                        void actions.setOn(automation, on)
                      }
                    />
                  </>
                }
              />
            </div>
          </StepPanel>
        )}
      </div>
      {adding && (
        <DialogShell
          open={!operation.review && !scopePending}
          onOpenChange={(open) => {
            if (!open) closeAdding();
          }}
          title="Add step"
          returnFocus={insertButton}
          primaryLabel="Add step"
          blockedReason={newName.trim() ? null : "Enter a step name."}
          busy={operation.busy}
          preventDismiss={operation.busy}
          onSubmit={saveNewStep}
          error={
            operation.failure && <FailureAlert failure={operation.failure} />
          }
        >
          <div className="grid gap-4">
            <label className="grid gap-1.5">
              <span>Name</span>
              <Input
                value={newName}
                maxLength={80}
                onChange={(event) => setNewName(event.target.value)}
              />
            </label>
            <label className="grid gap-1.5">
              <span>Kind</span>
              <Select
                value={newKind}
                onValueChange={(kind) => setNewKind(kind as TicketStatus)}
              >
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {KINDS.map((kind) => (
                    <SelectItem key={kind} value={kind}>
                      {kind}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </label>
          </div>
        </DialogShell>
      )}
    </div>
  );
}
