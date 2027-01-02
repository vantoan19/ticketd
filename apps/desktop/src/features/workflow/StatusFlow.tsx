/** The statuses as steps on a line, their tickets under them, and every rule of the line. */
import { LayoutGroup, m } from "motion/react";
import {
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Input } from "@/components/ui/input";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Presence } from "@/components/ui/motion";
import { Tooltip } from "@/components/ui/tooltip";
import { useStatusLine } from "@/components/ui/use-status-line";
import { StepPanel } from "@/features/automations/StepPanel";
import "@/features/automations/automations.css";
import type { Automation } from "@/features/automations/client";
import { toFailure } from "@/lib/api/bridge-failure";
import type { Project } from "@/lib/api/client";
import {
  projectStatusSourceClient,
  type ProjectStatusSource,
  type ProjectStatusSourceChange,
} from "@/lib/api/project-status-source";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  projectStatusesClient as client,
  workspaceStatusesClient,
  type ProjectStatuses,
  type RemovedProjectStatus,
  type StatusEdit,
} from "@/lib/api/project-statuses";
import type { TicketTagColor } from "@/lib/api/ticket-tag-groups";
import { plural } from "@/lib/format";
import { enterTransition, exitTransition, spring } from "@/lib/motion-tokens";
import type { TicketStatus } from "@/lib/statuses";
import { fillRead } from "@/lib/workspace-reads";
import { useRead } from "@/lib/workspace-reads/use-read";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import { aside, dragFrom, landing, moved } from "./drag";
import { WorkflowGraph } from "./WorkflowGraph";
import { WorkflowFocus } from "./WorkflowFocus";
import { WorkflowTrace } from "./WorkflowTrace";
import { MIN_GRAPH_ZOOM, workflowGraphLayout } from "./workflow-graph-layout";
import { useGraphPane } from "./use-graph-pane";
import { WorkflowColumn } from "./WorkflowColumn";
import "./workflow.css";
import { NameInput } from "./NameInput";
import {
  WorkflowNavigation,
  type StatusFlowIntent,
  type StatusReference,
} from "./navigation";
import { ProjectStatusSourceDialog } from "./ProjectStatusSourceDialog";
import { statusesRead, useSteps, type Step } from "./steps";
import { PanelStarts, StatusStarts } from "./Starts";
import { useStartActions, useStarts, type Does } from "./use-starts";
import { startsAt } from "./starts-at";
import { EVERYDAY_WORKFLOW_ID } from "@/lib/api/workflow-contract";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { WorkflowSetupReview } from "./WorkflowSetupReview";
import { useWorkflowChange } from "./use-workflow-change";
import { StepOutcomeList, StepOutcomes } from "./StepOutcomes";
import { ColorIcon, MoveTickets, StepSettings } from "./StepPanels";
import { StepWhoSettings } from "./StepWhoSettings";
import {
  WorkspaceStatusReview,
  type StatusReview,
} from "./WorkspaceStatusReview";

/** Colors a new status takes, calm ones first. */
const NEXT: TicketTagColor[] = ["teal", "orange", "purple", "green", "yellow"];
const EMPTY_STEP_STARTS: readonly Automation[] = [];
const EMPTY_PROJECT_NAMES: ReadonlyMap<string, string> = new Map();

/** A new status that has no name yet; it is not saved. */
type Draft = {
  key: string;
  after: string;
  kind: TicketStatus;
  color: TicketTagColor;
  isDefault: boolean;
};
type Drag = {
  key: string;
  steps: Step[];
  from: number;
  to: number;
  /** How far the lifted step has moved, and where it would land from the first step's place. */
  by: number;
  at: number;
  size: number;
  own: number;
  settling?: boolean;
};
type PendingIntent = { intent: StatusFlowIntent; copied: boolean };

export type WorkflowView = "graph" | "focus" | "list" | "board";

export function StatusFlow({
  project,
  projects,
  opened,
  initialIntent,
  onIntentConsumed,
  showOwnership = false,
  view = "board",
  onWorkspaceStatuses,
  onGraphFit,
}: {
  project?: Project | undefined;
  projects?: readonly Project[];
  /** The status to show open, asked for from its Board column. */
  opened?: string | undefined;
  showOwnership?: boolean;
  view?: WorkflowView;
  initialIntent?: StatusFlowIntent | undefined;
  onIntentConsumed?: (() => void) | undefined;
  onWorkspaceStatuses?: (intent?: StatusFlowIntent) => void;
  onGraphFit?: (fits: boolean) => void;
}) {
  const line = useStatusLine();
  const wrote = useWrote();
  const navigate = useContext(WorkflowNavigation);
  const projectId = project?.id ?? null;
  const scopeName = project?.name ?? "Workspace";
  const statuses = useRead(statusesRead, projectId);
  const [claims, setClaims] = useState<Record<string, string>>({});
  const saved = useSteps(statuses.value, claims);
  const [pendingIntent, setPendingIntent] = useState<PendingIntent | undefined>(
    initialIntent && { intent: initialIntent, copied: false },
  );
  const [projectChoice, setProjectChoice] = useState<{
    source?: ProjectStatusSource;
    intent?: StatusFlowIntent;
  } | null>(null);
  const [sourceOverride, setSourceOverride] = useState<{
    previous: Project["status_source"];
    source: NonNullable<Project["status_source"]>;
  }>();
  /** A move or deletion on show before the core has answered. */
  const [override, setOverride] = useState<Step[] | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [selected, setSelected] = useState<string | null>(opened ?? null);
  const [focused, setFocused] = useState<string | null>(null);
  const [chosenOutcome, setChosenOutcome] = useState<{ id: string }>();
  const [trial, setTrial] = useState(false);
  const tryButton = useRef<HTMLButtonElement>(null);
  const outcomeOpener = useRef<HTMLButtonElement>(null);
  const { canvas, paneWidth, paneHeight } = useGraphPane();
  const reportedSource = sourceOverride?.source ?? project?.status_source;
  const sharesWorkspace =
    reportedSource === "workspace" && !statuses.value?.own;
  const outcomeSetup = useWorkflowSetup(
    selected !== null || view !== "board",
  ).value;
  const outcomeChange = useWorkflowChange();
  const owner = projectId ?? EVERYDAY_WORKFLOW_ID;
  const outcomeSteps =
    projectId && !sharesWorkspace
      ? outcomeSetup?.project_steps?.[projectId]
      : outcomeSetup?.workflows.find(({ id }) => id === EVERYDAY_WORKFLOW_ID)
          ?.steps;
  const routes = outcomeSetup?.routes ?? {};
  const trialStart = outcomeSteps?.find(({ start }) => start);
  const outcomeData = new Map(outcomeSteps?.map((step) => [step.id, step]));
  function withOutcomes(step: Step) {
    const entry = step.id ? outcomeData.get(step.id) : undefined;
    return entry
      ? {
          ...step,
          who: entry.who,
          says: entry.says,
          outcomes: entry.outcomes,
          only_outcomes: entry.only_outcomes,
          always_asks: entry.always_asks,
        }
      : step;
  }
  const { automations, agents } = useStarts();
  const { add, setOn } = useStartActions({ projectId });
  const [review, setReview] = useState<{
    item: Step;
    status: string;
    action: StatusReview;
  } | null>(null);
  const [naming, setNaming] = useState<string | null>(null);
  /** The name being typed, on the card or in the panel. A refresh leaves it alone. */
  const [typing, setTyping] = useState<{ key: string; text: string } | null>(
    null,
  );
  const [refused, setRefused] = useState<{ key: string; why: string } | null>(
    null,
  );
  // As a running save reads it when it lands.
  const latest = useRef(typing);
  useLayoutEffect(() => {
    latest.current = typing;
  });
  const [leaving, setLeaving] = useState<{
    key: string;
    to: string;
    count: number;
    /** How many Automations the deletion switches off. */
    automations: number;
  } | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** Bumped when steps come or go, so only then do the others glide; a drop is already in place. */
  const [glide, setGlide] = useState(0);
  const [said, say] = useState("");
  const flow = useRef<HTMLOListElement>(null);
  const focusAfter = useRef<string | null>(null);
  const firstClick = useRef<string | null>(null);
  const made = useRef(0);
  const saving = useRef(new Set<string>());
  /** Changes run one after another, each naming statuses as the last one left them. */
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const ids = useRef(new Map<string, string>());
  useLayoutEffect(() => {
    if (!focusAfter.current) return;
    // The last one: a card that is still leaving has a + of the same name before it.
    const target = [
      ...(flow.current?.querySelectorAll<HTMLElement>(focusAfter.current) ??
        []),
    ].at(-1);
    if (!target) return;
    target.focus();
    focusAfter.current = null;
  });

  if (sourceOverride && sourceOverride.previous !== project?.status_source)
    setSourceOverride(undefined);
  const needsOwnStatuses = sharesWorkspace || reportedSource === "built_in";
  const sharesNamedStatuses =
    sharesWorkspace && statuses.value?.statuses.some(({ id }) => id !== null);
  const readOnly = project?.archived === true;
  const openWorkspace =
    onWorkspaceStatuses ??
    (navigate
      ? (intent?: StatusFlowIntent) =>
          navigate({ tab: "statuses", ...(intent && { statusEdit: intent }) })
      : undefined);
  const base = readOnly ? saved : (override ?? saved);
  const draftStep: Step | null = draft && {
    key: draft.key,
    id: null,
    name: "",
    kind: draft.kind,
    color: draft.color,
    default: draft.isDefault,
    tickets: 0,
  };
  // The draft gives way to its saved status, which takes its key.
  let withDraft = base;
  if (!readOnly && draft && !base.some(({ key }) => key === draft.key)) {
    withDraft = [...base];
    const at = base.findIndex((step) => step.key === draft.after) + 1;
    withDraft.splice(at || base.length, 0, draftStep!);
  }
  const steps = readOnly ? saved : (drag?.steps ?? withDraft);
  const step = steps.find(({ key }) => key === selected);
  const graphSteps = steps.map(withOutcomes);
  const focusStep =
    graphSteps.find(({ key }) => key === (focused ?? selected)) ??
    graphSteps[0];
  const layout = workflowGraphLayout(graphSteps, routes);
  useLayoutEffect(() => {
    if (onGraphFit && paneWidth > 0 && !selected && !trial)
      onGraphFit(
        layout.width * MIN_GRAPH_ZOOM <= paneWidth &&
          (paneHeight <= 56 ||
            layout.height * MIN_GRAPH_ZOOM <= paneHeight - 56),
      );
  }, [
    layout.height,
    layout.width,
    onGraphFit,
    paneHeight,
    paneWidth,
    selected,
    trial,
  ]);
  // Another writer can take away a status that is open or about to be deleted.
  const going =
    leaving &&
    steps.some(({ key }) => key === leaving.key) &&
    steps.some(({ key }) => key === leaving.to)
      ? leaving
      : null;
  const same = (kind: TicketStatus) =>
    steps.filter((item) => item.kind === kind && item.key !== draft?.key);
  const needed = (item: Step) =>
    item.key !== draft?.key &&
    (item.kind === "Todo" || item.kind === "Done") &&
    same(item.kind).length === 1;
  const isDefault = (item: Step) =>
    same(item.kind).length > 1 && item.default && item.key !== draft?.key;
  const nameOf = (item: Step) =>
    typing?.key === item.key ? typing.text : item.name;
  const placeOf = (item: Step) => ({
    projectId,
    id: item.id,
    kind: item.kind,
  });
  const projectNameById = useMemo(
    () =>
      projects?.length
        ? new Map(projects.map((item) => [item.id, item.name]))
        : EMPTY_PROJECT_NAMES,
    [projects],
  );
  const sharingProjectIds = useMemo(
    () =>
      projectId === null
        ? projects
            ?.filter(({ status_source }) => status_source === "workspace")
            .map(({ id }) => id)
        : undefined,
    [projectId, projects],
  );
  const startsByStep = new Map<string, readonly Automation[]>();
  {
    for (const item of steps) {
      if (item.key === draft?.key) {
        startsByStep.set(item.key, EMPTY_STEP_STARTS);
      } else {
        startsByStep.set(
          item.key,
          startsAt(automations, {
            projectId,
            id: item.id,
            kind: item.kind,
            ...(sharingProjectIds && { sharingProjectIds }),
          }),
        );
      }
    }
  }
  const startsOf = (item: Step) =>
    startsByStep.get(item.key) ?? EMPTY_STEP_STARTS;
  /** A status as the core knows it: by ID, or by name while it is built in. */
  const refOf = (item: Step) =>
    ids.current.get(item.key) ?? item.id ?? item.name;
  function askForCurrentStatus() {
    line.show({
      message: "The status changed. Choose a current status to continue.",
    });
  }
  function runIntent({ intent, copied }: PendingIntent) {
    const find = ({ id, name, kind }: StatusReference) => {
      const exact =
        id === null ? undefined : saved.find((item) => item.id === id);
      if (exact || (id !== null && !copied)) return exact;
      const matches = saved.filter(
        (item) => item.name === name && item.kind === kind,
      );
      return matches.length === 1 ? matches[0] : undefined;
    };
    const item = find(intent.step);
    if (!item) {
      askForCurrentStatus();
      return;
    }
    if (intent.action === "open") select(item.key);
    else if (intent.action === "rename") rename(item);
    else if (intent.action === "delete") askDelete(item);
    else if (intent.action === "insert") insert(saved.indexOf(item) + 1);
    else if (intent.action === "move") {
      const beside = find(intent.beside);
      if (!beside || beside === item) {
        askForCurrentStatus();
        return;
      }
      const from = saved.indexOf(item);
      const index = saved.indexOf(beside);
      const to = index + (intent.after ? 1 : 0) - (from < index ? 1 : 0);
      if (from !== to) place(saved, from, to);
    }
  }
  function rename(item: Step) {
    if (chooseScope({ action: "rename", step: item })) return;
    select(item.key);
    setNaming(item.key);
    setTyping({ key: item.key, text: nameOf(item) });
  }
  function chooseScope(intent: StatusFlowIntent) {
    if (!needsOwnStatuses) return false;
    setProjectChoice(
      sharesWorkspace ? { intent } : { source: "private", intent },
    );
    return true;
  }
  async function reportSourceChange(receipt: ProjectStatusSourceChange) {
    const { from, to } = receipt.preview;
    const intent = projectChoice?.intent;
    const setSource = (source: ProjectStatusSource) =>
      setSourceOverride({
        previous: project?.status_source,
        source,
      });
    await wrote();
    setSource(to);
    setSelected(null);
    setProjectChoice(null);
    setPendingIntent(intent && { intent, copied: to === "private" });
    line.show({
      message: `${scopeName} ${to === "private" ? "now has its own statuses" : to === "workspace" ? "now uses Workspace statuses" : "now uses the built-in statuses"}.`,
      undo: async () => {
        await projectStatusSourceClient.undo(receipt);
        await wrote();
        setSource(from);
        setPendingIntent(undefined);
        setSelected(null);
        setDraft(null);
        stopNaming();
      },
    });
  }
  async function editStatus(status: string, edit: StatusEdit) {
    if (projectId !== null) return client.edit(projectId, status, edit);
    const result = await workspaceStatusesClient.edit(status, edit);
    if (result.result === "applied") return result.value;
    throw new Error("Review the impact before changing the status kind.");
  }

  function change(
    work: () => Promise<ProjectStatuses | void>,
    failed: (reason: unknown) => void = fail,
  ) {
    const next: Promise<boolean> = queue.current.then(async () => {
      try {
        const result = await work();
        await wrote(
          result
            ? { fills: [fillRead(statusesRead, projectId, result)] }
            : undefined,
        );
        return true;
      } catch (reason) {
        failed(reason);
        return false;
      } finally {
        // A later change still waits: its order stays on show until it lands.
        if (queue.current === next) setOverride(null);
      }
    });
    queue.current = next;
    return next;
  }
  function fail(reason: unknown) {
    const failure = describeFailure(reason, "change the statuses");
    line.show({
      tone: "error",
      message: toFailure(reason).message,
      details: failure.details,
    });
  }

  /** ⚡. A status still being named or saved gets its ID first. */
  function start(item: Step, does: Does) {
    select(item.key);
    void queue.current.then(() => {
      const id = ids.current.get(item.key) ?? item.id;
      // A name the core refused leaves nothing to start at.
      if (id || item.key !== draft?.key)
        return add({ ...placeOf(item), id }, does);
    });
  }

  function patch(item: Step, edit: StatusEdit) {
    if (draft && item.key === draft.key && !saving.current.has(item.key)) {
      setDraft({
        ...draft,
        ...(edit.color && { color: edit.color }),
        ...(edit.kind && {
          kind: edit.kind,
          isDefault: !same(edit.kind).length,
        }),
        ...(edit.default && { isDefault: true }),
      });
      return;
    }
    if (projectId === null && edit.kind && edit.kind !== item.kind) {
      setReview({
        item,
        status: refOf(item),
        action: { mode: "edit", edit: { ...edit, kind: edit.kind } },
      });
      return;
    }
    void change(async () => {
      const result = await editStatus(refOf(item), edit);
      say(
        edit.kind
          ? `${item.name} is now ${edit.kind}.`
          : edit.color
            ? `${item.name} is now ${edit.color}.`
            : `${item.name} is now the default for ${item.kind}.`,
      );
      return result;
    });
  }

  /** A new status goes. The focus returns to the + it came from. */
  function dropDraft(focus = true) {
    if (draft && focus)
      focusAfter.current = `[data-add-after="${draft.after}"]`;
    setDraft(null);
    setGlide((n) => n + 1);
    if (selected === draft?.key) setSelected(null);
    if (naming === draft?.key) setNaming(null);
    setTyping(null);
    setRefused(null);
  }
  function stopNaming() {
    setNaming(null);
    setTyping(null);
    setRefused(null);
  }

  /** Save the name being typed. `enter` lands on the + after, so Enter again adds the next one. */
  function commit(key: string, how: "enter" | "leave") {
    if (saving.current.has(key)) return;
    const item = steps.find((one) => one.key === key);
    if (!item) return;
    const text = (typing?.key === key ? typing.text : item.name).trim();
    const isNew = key === draft?.key;
    if (isNew && !text) {
      // Left unnamed for the panel, it waits there while the panel is in use.
      if (how === "enter") dropDraft();
      else setNaming(null);
      return;
    }
    if (!isNew && (!text || text === item.name)) {
      stopNaming();
      if (how === "enter") focusAfter.current = `[data-card="${key}"]`;
      return;
    }
    const before = base.find((one) => one.key === draft?.after);
    const known = new Set(base.map((one) => one.id));
    saving.current.add(key);
    void change(
      async () => {
        const added = { name: text, kind: item.kind, color: item.color };
        const place = before ? { after: refOf(before) } : {};
        let result = isNew
          ? projectId === null
            ? await workspaceStatusesClient.add(added, place)
            : await client.add(projectId, added, place)
          : await editStatus(refOf(item), { name: text });
        const id = result.statuses.find(
          (one) =>
            one.id &&
            one.name.toLowerCase() === text.toLowerCase() &&
            (!isNew || !known.has(one.id)),
        )?.id;
        if (id) {
          ids.current.set(key, id);
          setClaims((old) => ({ ...old, [id]: key }));
          if (isNew && item.default && same(item.kind).length)
            result = await editStatus(id, { default: true });
        }
        return result;
      },
      (reason) => setRefused({ key, why: toFailure(reason).message }),
    ).then((done) => {
      saving.current.delete(key);
      if (!done) return;
      if (isNew) setDraft((one) => (one?.key === key ? null : one));
      setRefused((one) => (one?.key === key ? null : one));
      say(isNew ? `Added ${text}.` : `Renamed ${item.name} to ${text}.`);
      const stop = () => {
        setNaming((one) => (one === key ? null : one));
        setTyping((one) => (one?.key === key ? null : one));
      };
      // Typed while this one saved: with the person still in the box it waits for
      // them, and else it is saved now.
      const later = latest.current?.key === key ? latest.current.text : "";
      const newer = later.trim();
      const id = ids.current.get(key) ?? item.id;
      if (newer && newer !== text && id) {
        const box = document.activeElement;
        if (box instanceof HTMLInputElement && box.value === later) return;
        void change(
          () => editStatus(id, { name: newer }),
          (reason) => setRefused({ key, why: toFailure(reason).message }),
        ).then((saved) => {
          if (!saved) return;
          stop();
          say(`Renamed ${text} to ${newer}.`);
        });
        return;
      }
      stop();
      if (how === "enter")
        focusAfter.current = isNew
          ? `[data-add-after="${key}"]`
          : `[data-card="${key}"]`;
    });
  }
  function cancelNaming(key: string) {
    if (key === draft?.key) return dropDraft();
    stopNaming();
    focusAfter.current = `[data-card="${key}"]`;
  }

  /** Open a step's panel, or none. A new status that never got a name goes. */
  function select(key: string | null) {
    if (draft && key !== draft.key) {
      if (typing?.key === draft.key && typing.text.trim() && !refused)
        commit(draft.key, "leave");
      // Another card was chosen: the focus stays there.
      else dropDraft(key === null);
    } else if (typing && typing.key !== key && !saving.current.has(typing.key))
      stopNaming();
    setSelected(key);
    if (key !== null) setFocused(key);
    setLeaving(null);
  }

  function editGraphOutcome(item: Step, id: string, opener: HTMLButtonElement) {
    setTrial(false);
    outcomeOpener.current = opener;
    setChosenOutcome({ id });
    select(item.key);
  }

  function insert(index: number) {
    // A + beside a step that never got a name moves that step.
    const before =
      steps[index - 1]!.key === draft?.key
        ? steps[index - 2]!
        : steps[index - 1]!;
    if (chooseScope({ action: "insert", step: before })) return;
    const kind: TicketStatus =
      before.kind === "Todo"
        ? index === steps.length
          ? "Done"
          : "In progress"
        : before.kind;
    const used = new Set(steps.map(({ color }) => color));
    const key = `new-${(made.current += 1)}`;
    setGlide((n) => n + 1);
    setDraft({
      key,
      after: before.key,
      kind,
      color: NEXT.find((color) => !used.has(color)) ?? "teal",
      isDefault: !same(kind).length,
    });
    setSelected(key);
    setNaming(key);
    setTyping({ key, text: "" });
    setRefused(null);
    setLeaving(null);
  }

  /** Put the step at `from` at `to`, beside its new neighbor. */
  function place(list: Step[], from: number, to: number) {
    const order = moved(list, from, to);
    const item = order[to]!;
    const next = order[to + 1];
    if (
      chooseScope({
        action: "move",
        step: item,
        beside: next ?? order[to - 1]!,
        after: !next,
      })
    )
      return;
    setOverride(order);
    say(`Moved ${item.name} to step ${to + 1} of ${order.length}.`);
    const placement = next
      ? { before: refOf(next) }
      : { after: refOf(order[to - 1]!) };
    void change(() =>
      projectId === null
        ? workspaceStatusesClient.move(refOf(item), placement)
        : client.move(projectId, refOf(item), placement),
    );
  }

  function askDelete(item: Step) {
    if (readOnly || needed(item)) return;
    if (chooseScope({ action: "delete", step: item })) return;
    if (item.key === draft?.key) return dropDraft();
    if (projectId === null) {
      setReview({ item, status: refOf(item), action: { mode: "delete" } });
      return;
    }
    void change(async () => {
      const preview = await client.removal(projectId, refOf(item));
      // Without a suggestion there is nothing to ask: the last Canceled status's
      // tickets show the built-in one.
      if (!preview.tickets || !preview.suggested) {
        await remove(item, null);
        return;
      }
      const suggested = preview.suggested;
      const to = saved.find((one) => one.id === suggested.id);
      if (!to) {
        askForCurrentStatus();
        return;
      }
      setSelected(item.key);
      setLeaving({
        key: item.key,
        to: to.key,
        count: preview.tickets,
        automations: preview.automations,
      });
    });
  }
  function hideRemovedStep(item: Step) {
    setGlide((n) => n + 1);
    setOverride(base.filter(({ key }) => key !== item.key));
    // Focus goes to the step that takes this one's place.
    const index = base.findIndex(({ key }) => key === item.key);
    const neighbor = base[index + 1] ?? base[index - 1];
    if (neighbor) focusAfter.current = `[data-card="${neighbor.key}"]`;
    setSelected(null);
    setLeaving(null);
  }
  /** Runs inside a queued change. */
  async function remove(item: Step, to: Step | null) {
    if (projectId === null) return;
    hideRemovedStep(item);
    const removal = await client.remove(
      projectId,
      refOf(item),
      to && refOf(to),
    );
    showRemoval(item, removal, to !== null);
  }
  function showRemoval(
    item: Step,
    removal: RemovedProjectStatus,
    pickedTarget: boolean,
  ) {
    // The first change may just have given the built-in statuses their IDs.
    const count = removal.tickets.length;
    ids.current.set(item.key, removal.status.id);
    setClaims((old) => ({ ...old, [removal.status.id]: item.key }));
    const moved = !count
      ? ""
      : removal.target
        ? ` ${plural(count, "ticket")} moved to ${removal.target.name}.`
        : ` ${plural(count, "ticket")} now ${count === 1 ? "shows" : "show"} Canceled.`;
    // Without a target there was no panel to say what pauses. That then takes the
    // place of the tickets: the line has no room for both beside Undo.
    const off = removal.switched_off?.length;
    const paused =
      !pickedTarget && off ? ` ${plural(off, "Automation")} paused.` : "";
    line.show({
      message:
        moved || paused
          ? `Deleted ${item.name}.${paused || moved}`
          : `Deleted ${item.name}`,
      undo: async () => {
        const left = await (
          projectId === null ? workspaceStatusesClient : client
        ).undoRemoval(removal);
        setGlide((n) => n + 1);
        await wrote();
        if (!left.length) return;
        line.show({
          message: `Restored ${item.name}. ${plural(left.length, "ticket")} moved since and stayed.`,
        });
      },
    });
  }

  /** Drag a card sideways (down, in a narrow window): the others make room, and it lands in the gap. */
  function grab(event: PointerEvent<HTMLElement>, item: Step, from: number) {
    if (readOnly || naming || going || draft) return;
    const list = flow.current!;
    const tall =
      getComputedStyle(list).getPropertyValue("--wf-tall").trim() === "1";
    const zoom = list.getBoundingClientRect().width / list.offsetWidth || 1;
    const places = [...list.querySelectorAll<HTMLElement>("[data-step]")].map(
      (node) => {
        const box = node.getBoundingClientRect();
        return tall
          ? { start: box.top, size: box.height }
          : { start: box.left, size: box.width };
      },
    );
    const gap =
      places.length > 1
        ? places[1]!.start - places[0]!.start - places[0]!.size
        : 0;
    const size = (places[from]!.size + gap) / zoom;
    const own = places[from]!.size / zoom;
    const origin = places[from]!.start - places[0]!.start;
    const order = steps;
    let to = from;
    const land = () => {
      const there = places[to]!;
      return (
        ((to > from
          ? there.start + there.size - places[from]!.size
          : there.start) -
          places[0]!.start) /
        zoom
      );
    };
    const lifted = { key: item.key, steps: order, from, size, own };
    dragFrom(event, {
      move: ({ dx, dy }) => {
        const by = tall ? dy : dx;
        to = landing(
          places,
          from,
          places[from]!.start + places[from]!.size / 2 + by,
        );
        setDrag({ ...lifted, to, by: by / zoom, at: land() });
      },
      end: (keep) => {
        if (!keep) to = from;
        const at = land();
        setDrag({ ...lifted, to, by: at - origin / zoom, at, settling: true });
        setTimeout(() => {
          setDrag(null);
          if (to !== from) place(order, from, to);
        }, 170);
      },
    });
  }

  function cardKey(event: KeyboardEvent, item: Step, index: number) {
    if (readOnly) return;
    if (event.key === "F2") {
      event.preventDefault();
      rename(item);
    }
    const by = !event.altKey
      ? 0
      : event.key === "ArrowLeft" || event.key === "ArrowUp"
        ? -1
        : event.key === "ArrowRight" || event.key === "ArrowDown"
          ? 1
          : 0;
    if (by) {
      // Alt and an arrow otherwise go back and forward in the window.
      event.preventDefault();
      event.stopPropagation();
      const to = index + by;
      if (to < 0 || to >= steps.length || draft) return;
      setGlide((n) => n + 1);
      focusAfter.current = `[data-card="${item.key}"]`;
      place(steps, index, to);
    }
    if (event.key === "Delete") askDelete(item);
  }

  const replay = useRef<(intent: PendingIntent) => void>(null);
  useLayoutEffect(() => {
    replay.current = (intent) => {
      onIntentConsumed?.();
      runIntent(intent);
    };
  });
  const canReplay = statuses.current && !readOnly && !needsOwnStatuses;
  useEffect(() => {
    if (!pendingIntent || !canReplay) return;
    const timer = setTimeout(() => {
      setPendingIntent(undefined);
      replay.current?.(pendingIntent);
    }, 0);
    return () => clearTimeout(timer);
  }, [pendingIntent, canReplay]);

  if (!statuses.value || (sourceOverride && statuses.failure))
    return (
      <div className="flow-body" data-panel="none">
        {statuses.failure && (
          <p className="wf-foot" role="alert">
            {statuses.failure.title}.{" "}
            <Button
              variant="ghost"
              size="sm"
              onClick={() => void statuses.retry()}
            >
              Retry
            </Button>
          </p>
        )}
        {!statuses.failure && !project && (
          <p className="wf-scope-note" role="status">
            Loading Workspace statuses…
          </p>
        )}
      </div>
    );

  return (
    <div
      className="flow-body"
      data-panel={step || trial ? undefined : "none"}
      onClickCapture={(event) => {
        // The first click opens the panel and everything moves over, so a second one belongs to the step that was clicked first.
        if (event.detail === 1)
          firstClick.current =
            (event.target as HTMLElement).closest<HTMLElement>("[data-card]")
              ?.dataset.card ?? null;
        else if (event.detail === 2 && !going && !readOnly) {
          const item = steps.find(({ key }) => key === firstClick.current);
          if (!item) return;
          event.stopPropagation();
          event.preventDefault();
          rename(item);
        }
      }}
    >
      <div
        ref={canvas}
        className="wf-canvas q-scroll"
        onClick={(event) => {
          const on = event.target as HTMLElement;
          if (
            !readOnly &&
            event.currentTarget.contains(on) &&
            !on.closest("button, input")
          )
            select(null);
        }}
      >
        {!project && !statuses.value.own && (
          <p className="wf-scope-note">
            The Workspace uses the built-in statuses.
          </p>
        )}
        {project && (showOwnership || reportedSource !== undefined) && (
          <div className="wf-scope-note flex flex-wrap items-center gap-2">
            <span>
              {project.name}{" "}
              {sharesNamedStatuses
                ? "uses Workspace statuses."
                : sharesWorkspace
                  ? "follows the Workspace, which uses the built-in statuses."
                  : statuses.value.own
                    ? "uses its own statuses."
                    : "uses the built-in statuses."}
            </span>{" "}
            {sharesWorkspace && openWorkspace && (
              <Button variant="link" size="sm" onClick={() => openWorkspace()}>
                Open Workspace statuses
              </Button>
            )}
            {!readOnly &&
              reportedSource !== undefined &&
              (sharesWorkspace ? (
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="outline" size="sm">
                      Status settings{" "}
                      <DesktopIcon name="ChevronDown" data-icon="inline-end" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuItem
                      onSelect={() => setProjectChoice({ source: "private" })}
                    >
                      Use {scopeName}’s own statuses…
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onSelect={() => setProjectChoice({ source: "built_in" })}
                    >
                      Use built-in statuses…
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              ) : (
                <>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => setProjectChoice({ source: "workspace" })}
                  >
                    Use Workspace statuses…
                  </Button>
                  {reportedSource === "built_in" ? (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setProjectChoice({ source: "private" })}
                    >
                      Use {scopeName}’s own statuses…
                    </Button>
                  ) : (
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => setProjectChoice({ source: "built_in" })}
                    >
                      Use built-in statuses…
                    </Button>
                  )}
                </>
              ))}
          </div>
        )}
        {trialStart && view !== "board" && (
          <div className="wf-named-overview">
            <Button
              ref={tryButton}
              variant="outline"
              size="sm"
              aria-pressed={trial}
              onClick={() => setTrial(!trial)}
            >
              <DesktopIcon name="Play" size={14} /> Try it
            </Button>
          </div>
        )}
        {view === "graph" && !naming && !going ? (
          <WorkflowGraph
            name={scopeName}
            steps={graphSteps}
            layout={layout}
            paneWidth={paneWidth}
            paneHeight={paneHeight}
            busy={readOnly}
            onInsert={(index) => insert(index)}
            onMove={(from, to) => {
              if (!readOnly && from !== to) place(steps, from, to);
            }}
            onOutcome={editGraphOutcome}
            card={(item, index) => (
              <button
                type="button"
                className="wf-card"
                data-card={item.key}
                aria-pressed={selected === item.key}
                aria-label={`${item.name}, ${item.kind}, ${plural(item.tickets, "ticket")}, step ${index + 1} of ${steps.length}`}
                onClick={() => {
                  if (!readOnly) {
                    setTrial(false);
                    select(item.key);
                  }
                }}
                onKeyDown={(event) => {
                  if (readOnly) return;
                  if (event.key === "F2") {
                    event.preventDefault();
                    rename(item);
                  }
                  if (event.key === "Delete") {
                    event.preventDefault();
                    askDelete(item);
                  }
                  if (
                    !event.altKey ||
                    ![
                      "ArrowLeft",
                      "ArrowRight",
                      "ArrowUp",
                      "ArrowDown",
                    ].includes(event.key)
                  )
                    return;
                  event.preventDefault();
                  event.stopPropagation();
                  const to =
                    index +
                    (event.key === "ArrowLeft" || event.key === "ArrowUp"
                      ? -1
                      : 1);
                  if (to >= 0 && to < steps.length) place(steps, index, to);
                }}
              >
                <KindLine item={item} count={item.tickets} />
                <span className="wf-card-name">{item.name}</span>
              </button>
            )}
          />
        ) : view === "focus" && focusStep && !naming && !going ? (
          <WorkflowFocus
            item={focusStep}
            steps={graphSteps}
            routes={routes}
            agents={agents}
            project={projectId}
            projectNames={projectNameById}
            onSelect={(item) => setFocused(item.key)}
            onEdit={() => {
              setTrial(false);
              select(focusStep.key);
            }}
            onOutcome={editGraphOutcome}
          />
        ) : (
          <LayoutGroup>
            <ol
              ref={flow}
              className="wf-flow"
              style={{ "--wf-steps": steps.length } as CSSProperties}
              data-dragging={drag ? "" : undefined}
              data-view={view}
              aria-label={
                project
                  ? `Statuses of ${project.name}, in order`
                  : "Workspace statuses"
              }
            >
              <Presence mode="popLayout" initial={false}>
                {steps.map((item, index) => {
                  const isLeaving = going?.key === item.key;
                  const isTarget = going?.to === item.key;
                  const before = steps[index - 1];
                  const name = nameOf(item);
                  const shift = drag
                    ? ({
                        "--wf-shift": `${drag.key === item.key ? drag.by : aside(index, drag.from, drag.to, drag.size)}px`,
                      } as CSSProperties)
                    : undefined;
                  return (
                    <m.li
                      key={item.key}
                      layout="position"
                      layoutDependency={glide}
                      data-step=""
                      className="wf-step"
                      data-selected={selected === item.key || undefined}
                      data-lifted={drag?.key === item.key || undefined}
                      data-leaving={isLeaving || undefined}
                      data-target={isTarget || undefined}
                      initial={{ opacity: 0, scale: 0.96 }}
                      animate={{ opacity: 1, scale: 1 }}
                      exit={{
                        opacity: 0,
                        scale: 0.96,
                        transition: exitTransition(),
                      }}
                      transition={{
                        ...enterTransition(),
                        layout: spring("glide"),
                      }}
                    >
                      <div
                        className="wf-shift"
                        data-settling={drag?.settling || undefined}
                        style={shift}
                      >
                        {before && !readOnly && (
                          <span className="wf-line">
                            <Tooltip content="Add a status here">
                              <button
                                type="button"
                                className="wf-add"
                                data-add-after={before.key}
                                aria-label={`Add a status between ${nameOf(before) || "the new status"} and ${name || "the new status"}`}
                                onClick={() => insert(index)}
                              >
                                <DesktopIcon name="Plus" size={14} />
                              </button>
                            </Tooltip>
                          </span>
                        )}
                        {!readOnly &&
                        !needsOwnStatuses &&
                        naming === item.key ? (
                          <div className="wf-card" data-naming="">
                            <KindLine item={item} count={item.tickets} />
                            <NameInput
                              value={name}
                              invalid={refused?.key === item.key}
                              onText={(text) => {
                                setTyping({ key: item.key, text });
                                setRefused(null);
                              }}
                              onEnter={() => commit(item.key, "enter")}
                              onLeave={() => commit(item.key, "leave")}
                              onEscape={() => cancelNaming(item.key)}
                            />
                          </div>
                        ) : (
                          <button
                            type="button"
                            className="wf-card"
                            data-card={item.key}
                            aria-pressed={selected === item.key}
                            aria-disabled={readOnly || undefined}
                            aria-label={`${name || "New status"}, ${item.kind}${isDefault(item) ? ", default" : ""}, ${plural(item.tickets, "ticket")}, step ${index + 1} of ${steps.length}`}
                            onPointerDown={(event) => grab(event, item, index)}
                            onClick={() => {
                              if (readOnly) return;
                              if (item.key === draft?.key && !name) {
                                setSelected(item.key);
                                setNaming(item.key);
                              } else if (going && !isLeaving)
                                setLeaving({ ...going, to: item.key });
                              else
                                select(selected === item.key ? null : item.key);
                            }}
                            onKeyDown={(event) => cardKey(event, item, index)}
                          >
                            <KindLine
                              item={item}
                              isDefault={isDefault(item)}
                              count={
                                isTarget
                                  ? `${item.tickets} + ${going.count}`
                                  : item.tickets
                              }
                            />
                            <Tooltip content={name} overflowOnly>
                              <span className="wf-card-name">
                                {name || <i>Name</i>}
                              </span>
                            </Tooltip>
                          </button>
                        )}
                        {view === "list" && (
                          <StepOutcomeList
                            item={withOutcomes(item)}
                            steps={steps}
                          />
                        )}
                        <StatusStarts
                          name={name}
                          automations={startsOf(item)}
                          agents={agents}
                          {...(!readOnly &&
                            !sharesWorkspace &&
                            (projectId !== null || item.id) && {
                              onAdd: (does) => start(item, does),
                            })}
                        />
                        {view === "board" && (
                          <WorkflowColumn
                            project={projectId}
                            projectNameById={projectNameById}
                            step={item.key === draft?.key ? null : item}
                            arriving={
                              isTarget
                                ? steps.find(({ key }) => key === going.key)!
                                : null
                            }
                            gone={isLeaving}
                            glide={glide}
                          />
                        )}
                      </div>
                    </m.li>
                  );
                })}
              </Presence>
              {drag && (
                <li
                  className="wf-land"
                  aria-hidden="true"
                  style={
                    {
                      "--wf-at": `${drag.at}px`,
                      "--wf-own": `${drag.own}px`,
                    } as CSSProperties
                  }
                />
              )}
              {!readOnly && steps.length > 0 && (
                <li className="wf-end">
                  <Tooltip content="Add status">
                    <button
                      type="button"
                      className="wf-add-end"
                      data-add-after={steps.at(-1)!.key}
                      aria-label="Add a status at the end"
                      onClick={() => insert(steps.length)}
                    >
                      <DesktopIcon name="Plus" size={16} />
                    </button>
                  </Tooltip>
                </li>
              )}
            </ol>
          </LayoutGroup>
        )}
        {!sharesNamedStatuses && (
          <p className="wf-foot">
            {readOnly ? (
              `${scopeName} is archived. Reactivate it to change its statuses.`
            ) : (
              <>
                {project &&
                  !statuses.value.own &&
                  `${scopeName} uses the standard statuses. Change one and it gets its own. `}
                Drag a step or press Alt and an arrow key to move it. Tickets
                can go to any step. Canceled and Duplicate are always there.
              </>
            )}
          </p>
        )}
        <p className="sr-only" role="status">
          {said}
        </p>
      </div>
      {trial && trialStart && (
        <WorkflowTrace
          key={trialStart.id}
          name={scopeName}
          start={trialStart}
          routes={routes}
          steps={outcomeSteps ?? []}
          agents={agents}
          type={undefined}
          onClose={() => {
            setTrial(false);
            tryButton.current?.focus();
          }}
        />
      )}
      {step &&
        !trial &&
        !readOnly &&
        (going ? (
          <StepPanel
            key="leaving"
            title={`Delete ${step.name}?`}
            icon={<ColorIcon item={step} />}
            onClose={() => {
              setLeaving(null);
              focusAfter.current = `[data-card="${step.key}"]`;
            }}
          >
            <MoveTickets
              count={going.count}
              others={steps.filter(
                ({ key }) => key !== step.key && key !== draft?.key,
              )}
              to={going.to}
              automations={going.automations}
              onTo={(to) => setLeaving({ ...going, to })}
              onCancel={() => setLeaving(null)}
              onDelete={() => {
                const to = steps.find(({ key }) => key === going.to)!;
                void change(() => remove(step, to));
              }}
            />
          </StepPanel>
        ) : (
          <StepPanel
            key={step.key}
            title={nameOf(step) || "New status"}
            icon={<ColorIcon item={step} />}
            onClose={() => {
              // A new status that never got a name goes, card and all.
              select(null);
              setChosenOutcome(undefined);
              const route = outcomeOpener.current;
              outcomeOpener.current = null;
              if (route?.isConnected) route.focus();
              else if (step.key !== draft?.key)
                focusAfter.current = `[data-card="${step.key}"]`;
            }}
            onDelete={() => askDelete(step)}
          >
            {needsOwnStatuses ? (
              <>
                <label className="flow-panel-section">
                  <span>Name</span>
                  <Input value={step.name} readOnly />
                </label>
                <div className="flow-panel-section">
                  <p className="flow-panel-note">Kind · {step.kind}</p>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() => rename(step)}
                  >
                    Change status…
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={needed(step)}
                    onClick={() => askDelete(step)}
                  >
                    Delete status…
                  </Button>
                </div>
                {sharesWorkspace && step.id && outcomeData.has(step.id) && (
                  <div className="flow-panel-section">
                    <StepOutcomeList item={withOutcomes(step)} steps={steps} />
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => chooseScope({ action: "open", step })}
                    >
                      Edit outcomes…
                    </Button>
                  </div>
                )}
                {startsOf(step).length > 0 && (
                  <PanelStarts
                    name={step.name}
                    automations={startsOf(step)}
                    agents={agents}
                  />
                )}
              </>
            ) : (
              <StepSettings
                project={project?.name ?? "The Workspace"}
                item={step}
                name={nameOf(step)}
                refused={refused?.key === step.key ? refused.why : null}
                twins={
                  same(step.kind).length > (step.key === draft?.key ? 0 : 1)
                }
                isDefault={
                  step.key === draft?.key ? step.default : isDefault(step)
                }
                needed={needed(step)}
                onName={(text) => {
                  setTyping({ key: step.key, text });
                  setRefused(null);
                }}
                onNamed={(how) => commit(step.key, how)}
                onRevert={
                  step.key === draft?.key
                    ? () => dropDraft()
                    : typing?.key === step.key
                      ? stopNaming
                      : undefined
                }
                onChange={(edit) => patch(step, edit)}
                onDelete={() => askDelete(step)}
                who={
                  step.id &&
                  outcomeData.has(step.id) && (
                    <StepWhoSettings
                      key={step.key}
                      step={withOutcomes(step)}
                      busy={outcomeChange.busy}
                      project={project}
                      save={(entries, saved) =>
                        void outcomeChange.apply({
                          request: {
                            changes: [
                              {
                                kind: "save_step",
                                workflow: owner,
                                id: step.id,
                                entries,
                              },
                            ],
                          },
                          title: `Change who has ${step.name}?`,
                          label: "Apply change",
                          message: `Updated ${step.name}`,
                          onApplied: saved,
                        })
                      }
                    />
                  )
                }
                outcomes={
                  step.id &&
                  outcomeData.has(step.id) && (
                    <StepOutcomes
                      reviewsOnce={outcomeSetup?.plans_review_once}
                      item={withOutcomes(step)}
                      steps={steps}
                      busy={outcomeChange.busy}
                      focusOutcome={chosenOutcome}
                      save={(entries, saved) =>
                        void outcomeChange.apply({
                          request: {
                            changes: [
                              {
                                kind: "save_step",
                                workflow: owner,
                                id: step.id,
                                entries,
                              },
                            ],
                          },
                          title: `Change outcomes for ${step.name}?`,
                          label: "Apply change",
                          message: `Updated outcomes for ${step.name}`,
                          onApplied: saved,
                        })
                      }
                    />
                  )
                }
                starts={
                  nameOf(step) &&
                  (projectId !== null ||
                    step.id ||
                    startsOf(step).length > 0) && (
                    <PanelStarts
                      name={nameOf(step)}
                      automations={startsOf(step)}
                      agents={agents}
                      {...((projectId !== null || step.id) && {
                        onAdd: (does: Does) => start(step, does),
                      })}
                      onSwitch={(automation, on) => void setOn(automation, on)}
                    />
                  )
                }
              />
            )}
          </StepPanel>
        ))}
      {outcomeChange.review && (
        <WorkflowSetupReview
          key={outcomeChange.review.preview.basis}
          review={outcomeChange.review}
          busy={outcomeChange.busy}
          failure={outcomeChange.failure}
          onClose={outcomeChange.cancelReview}
          onSubmit={(moves) => {
            const review = outcomeChange.review;
            if (review)
              void outcomeChange.apply(review, {
                basis: review.preview.basis,
                moves,
              });
          }}
        />
      )}
      {review && (
        <WorkspaceStatusReview
          item={review.item}
          status={review.status}
          action={review.action}
          others={saved.filter(({ key }) => key !== review.item.key)}
          onClose={() => setReview(null)}
          onEdited={(value) => {
            if (review.action.mode !== "edit") return;
            const { kind } = review.action.edit;
            setReview(null);
            void change(async () => {
              say(`${review.item.name} is now ${kind}.`);
              return value;
            });
          }}
          onRemoved={(removal) => {
            setReview(null);
            void change(async () => {
              hideRemovedStep(review.item);
              showRemoval(review.item, removal, removal.target !== null);
            });
          }}
        />
      )}
      {project && projectChoice && (
        <ProjectStatusSourceDialog
          project={project}
          projects={projects ?? []}
          {...(projectChoice.source && {
            initialSource: projectChoice.source,
          })}
          onWorkspace={() => {
            const intent = projectChoice.intent;
            setProjectChoice(null);
            openWorkspace?.(intent);
          }}
          onApplied={reportSourceChange}
          onClose={() => setProjectChoice(null)}
        />
      )}
    </div>
  );
}

const KindLine = ({
  item,
  count,
  isDefault = false,
}: {
  item: Step;
  count: ReactNode;
  isDefault?: boolean;
}) => (
  <span className="wf-card-kind">
    <ColorIcon item={item} />
    {(item.kind !== item.name || isDefault) && (
      <span className="truncate">
        {item.kind !== item.name && item.kind}
        {isDefault &&
          (item.kind !== item.name ? (
            <span className="wf-default"> · default</span>
          ) : (
            "Default"
          ))}
      </span>
    )}
    <span className="wf-count">{count}</span>
  </span>
);
