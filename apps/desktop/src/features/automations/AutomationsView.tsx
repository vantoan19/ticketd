import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import { useHarnessCatalog } from "@/features/chats/harness-catalog";
import {
  memo,
  type ComponentProps,
  use,
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useSteady } from "@/lib/steady";
import { keepUnchanged } from "@/lib/workspace-reads";
import {
  ArrowRight,
  Bot,
  CalendarClock,
  FlaskConical,
  History,
  Tag,
  Workflow,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { FailureState } from "@/components/ui/failure-alert";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Alert, AlertActions, AlertDescription } from "@/components/ui/alert";
import { EmptyState } from "@/components/ui/empty-state";
import { enter } from "@/components/ui/enter";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import {
  sameRowProps,
  useGroupedListFocus,
  type GroupedListItemProps,
} from "@/components/ui/use-grouped-list";
import { Item } from "@/components/ui/item";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  AutomationRowActions,
  AutomationRowDialogs,
  type RowDialog,
} from "@/features/automations/AutomationRowMenu";
import { AgentForm } from "@/features/automations/AgentForm";
import { AutomationEditor } from "@/features/automations/AutomationEditor";
import {
  automationsClient,
  type ReportRead,
  type Automation,
  type AutomationAgent,
  type AutomationAgentSettings,
  type AutomationDefinition,
  type AutomationExample,
  type ListedRun,
  definitionOf,
} from "@/features/automations/client";
import {
  scheduleText,
  statusText,
  typeText,
} from "@/features/automations/automation-text";
import { WorkspaceStatusColumns } from "@/features/tickets/workspace-statuses";
import {
  client,
  type Project,
  type ProjectStatusColumn,
} from "@/lib/api/client";
import { AllRunsList } from "@/features/automations/RunsList";
import {
  StepStartPane,
  StepStartsList,
} from "@/features/automations/StepStarts";
import { stepStartId } from "@/features/automations/step-names";
import { useStepAutomations } from "@/features/workflow/step-starts";
import { useStepSwitch } from "@/features/workflow/use-step-switch";
import { LoadingRows } from "@/components/ui/loading-rows";
import { RunNavigation } from "@/features/automations/navigation";
import { RunView } from "@/features/automations/RunView";
import { runStatusText } from "@/features/automations/runs-model";
import { chatTime } from "@/features/chats/model";
import { LONG_LIST } from "@/features/automations/runs-model";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import { useOnWorkspaceChange } from "@/lib/workspace-change";
import { emptyCopy } from "@/lib/empty-copy-views";
import "@/features/chats/chats.css";
import "@/features/automations/automations.css";

type Tab = "automations" | "agents" | "runs";
const TAB_NAMES = {
  automations: { title: "Automations", list: "Automation list" },
  agents: { title: "Agents", list: "Agent list" },
  runs: { title: "Runs", list: "Run list" },
} as const;

/** What the empty page offers to start from. The core holds what each creates. */
const EXAMPLES = [
  {
    example: "triage_tagged_tickets",
    icon: Tag,
    title: "Triage tagged tickets",
    sub: "When a ticket is tagged, an agent triages it.",
  },
  {
    example: "verify_ready_for_testing",
    icon: FlaskConical,
    title: "Verify what is ready for testing",
    sub: "Check ready work, then mark it Done or tag it needs-fix.",
  },
  {
    example: "weekly_summary",
    icon: CalendarClock,
    title: "Weekly summary",
    sub: "Every Monday, an agent writes up the week.",
  },
] as const satisfies { example: AutomationExample; [key: string]: unknown }[];

/** The list pane's 300px plus the detail pane's 480px, as in Chats. */
const STACK_MIN_WIDTH = 780;
const PANEL_STYLE = {
  display: "flex",
  flexDirection: "column",
  overflow: "hidden",
} as const;

/** What starts an Automation, as its list row says it. */
function startedBy(
  automation: Automation,
  projects: Project[],
  workspaceStatuses: readonly ProjectStatusColumn[] | undefined,
  workflow: WorkflowSetup | undefined,
) {
  const { trigger } = automation;
  if (!trigger) return "no trigger yet";
  if (trigger.kind === "tag_added" || trigger.kind === "tag_removed") {
    const tag = trigger.tag.trim();
    if (!tag) return "no tag yet";
    return trigger.kind === "tag_added" ? tag : `${tag} removed`;
  }
  if (trigger.kind === "schedule") return scheduleText(trigger.schedule);
  if (trigger.kind === "by_hand") return "By hand";
  if (trigger.kind === "status_changed")
    return trigger.to
      ? `Status → ${statusText(trigger.to, trigger.to_project_status, projects, workspaceStatuses, automation.deleted_statuses)}`
      : "no status yet";
  if (trigger.kind === "ticket_type_changed")
    return trigger.to
      ? `Type → ${typeText(trigger.to, workflow)}`
      : "no ticket type yet";
  return ROW_TRIGGERS[trigger.kind];
}

/** The mark of an Automation's row: what starts it. */
function triggerIcon(trigger: Automation["trigger"]): DesktopIconName {
  switch (trigger?.kind) {
    case "by_hand":
      return "Play";
    case "schedule":
      return "CalendarClock";
    case "tag_added":
    case "tag_removed":
      return "Tag";
    case "ticket_created":
    case "ticket_updated":
    case "activity_created":
    case "agent_assigned":
      return "Zap";
    default:
      return "Workflow";
  }
}
const ROW_TRIGGERS = {
  ticket_created: "Ticket created",
  ticket_updated: "Ticket updated",
  activity_created: "Update posted",
  agent_assigned: "Agent assigned",
} as const;

/**
 * A long library under what it asks of the person: the ones that cannot run
 * yet, the ones that can, and the ones switched off. A short one is one list.
 */
function libraryGroups(automations: Automation[]) {
  if (automations.length <= LONG_LIST) return undefined;
  const group = (automation: Automation) =>
    automation.problems.length > 0
      ? "Needs you"
      : !automation.enabled && automation.trigger?.kind !== "by_hand"
        ? "Off"
        : "On";
  return (["Needs you", "On", "Off"] as const)
    .map((label) => ({
      label,
      automations: automations.filter((item) => group(item) === label),
    }))
    .filter((item) => item.automations.length > 0);
}

type AutomationRunSummary = {
  latest: ListedRun;
  hasActive: boolean;
  needsYou: boolean;
};

const AutomationRow = memo(function AutomationRow({
  automation,
  latest,
  stopsRuns,
  selected,
  projects,
  workspaceStatuses,
  workflow,
  roving,
  onOpen,
  onSetEnabled,
  onRename,
  onDuplicate,
  onDelete,
}: {
  automation: Automation;
  latest: ListedRun | undefined;
  stopsRuns: boolean;
  selected: boolean;
  projects: Project[];
  workspaceStatuses: readonly ProjectStatusColumn[] | undefined;
  workflow: WorkflowSetup | undefined;
  roving: GroupedListItemProps;
  onOpen: (id: string) => void;
  onSetEnabled: (automation: Automation, enabled: boolean) => void;
  onRename: (automation: Automation) => void;
  onDuplicate: (id: string) => void;
  onDelete: (automation: Automation) => void;
}) {
  const byHand = automation.trigger?.kind === "by_hand";
  const problem = automation.problems[0]?.message;
  // Off says so; one that can run says how its latest run stands.
  const state = automation.arrived_off
    ? "Off on this desktop"
    : !automation.enabled && !byHand
      ? "Off"
      : latest
        ? runStatusText(latest)
        : byHand
          ? null
          : "On";
  return (
    <li>
      <ContextMenuTarget
        label={`${automation.name.trim() || "New Automation"} actions`}
        selected={selected}
        menu={() => (
          <AutomationRowActions
            automation={automation}
            stopsRuns={stopsRuns}
            onOpen={() => onOpen(automation.id)}
            onSetEnabled={(enabled) => onSetEnabled(automation, enabled)}
            onRename={() => onRename(automation)}
            onDuplicate={() => onDuplicate(automation.id)}
            onDelete={() => onDelete(automation)}
          />
        )}
      >
        <Item asChild variant="navigator">
          <button
            type="button"
            className="chat-row"
            data-automation-id={automation.id}
            data-needs-setup={problem ? "" : undefined}
            {...roving}
            // One that is run by hand is neither on nor off.
            data-off={
              (!automation.enabled && automation.trigger?.kind !== "by_hand") ||
              undefined
            }
            aria-current={selected ? "true" : undefined}
            onClick={() => onOpen(automation.id)}
          >
            <span className="chat-row-mark">
              <DesktopIcon name={triggerIcon(automation.trigger)} size={15} />
            </span>
            <Tooltip
              overflowOnly
              content={automation.name.trim() || "New Automation"}
            >
              <span className="chat-row-title">
                {automation.name.trim() || "New Automation"}
              </span>
            </Tooltip>
            <span className="chat-row-time">
              {latest && chatTime(latest.created_at)}
            </span>
            <span className="chat-row-sub">
              <span>
                {startedBy(automation, projects, workspaceStatuses, workflow)}
              </span>
              {problem ? (
                <Tooltip overflowOnly content={problem}>
                  <span className="mgmt-automation-state">Needs setup</span>
                </Tooltip>
              ) : (
                state && <span className="mgmt-automation-state">{state}</span>
              )}
            </span>
          </button>
        </Item>
      </ContextMenuTarget>
    </li>
  );
}, sameRowProps);

/**
 * The Automations screen, in the Chats list-and-detail split. The list header
 * switches between Automations, Agents and Runs. An Automation or an agent
 * opens beside the list and is edited in place; a run opens on its own view.
 */
export function WorkspaceAutomationsView(
  props: Omit<ComponentProps<typeof AutomationsView>, "workflow">,
) {
  const workflow = useWorkflowSetup().value;
  return <AutomationsView {...props} workflow={workflow} />;
}

export function AutomationsView({
  workflow,
  openRun,
  onRunOpened,
  openAutomation: asking,
  onAutomationOpened,
}: {
  workflow?: WorkflowSetup | undefined;
  /** An Automation to open, asked for from a status it starts at. */
  openAutomation?: { id: string; key: number } | null;
  onAutomationOpened?: () => void;
  /** A run to open, asked for elsewhere; a new `key` asks again. */
  openRun?: { id: string; key: number } | null;
  /**
   * The run asked for was opened, or could not be: the asker forgets it, so
   * coming back to this page later shows the list, not that run again.
   */
  onRunOpened?: () => void;
}) {
  const harnessCatalog = useHarnessCatalog();
  const stepRead = useStepAutomations();
  const stepStarts = stepRead.value ?? [];
  const stepSwitch = useStepSwitch();
  /** The steps' heading is closed until the person opens it. */
  const [stepsOpen, setStepsOpen] = useState(false);
  const [tab, setTab] = useState<Tab>("automations");
  /** The run open in place of its Automation. */
  const [run, setRun] = useState<string | null>(null);
  /** null until the first load answers. */
  const [automations, setAutomations] = useState<Automation[] | null>(null);
  const [agents, setAgents] = useState<AutomationAgent[] | null>(null);
  /** Every run, newest first. Loaded on any tab: the Runs tab marks one that needs the person. */
  const [runs, setRuns] = useState<ListedRun[] | null>(null);
  /** What is open in each list; the other tab keeps its own. */
  const [openIds, setOpenIds] = useState<Record<Tab, string | null>>({
    automations: null,
    agents: null,
    runs: null,
  });
  const [expanded, setExpanded] = useState(false);
  /** The dialog an Automation row's menu opened. */
  const [rowDialog, setRowDialog] = useState<RowDialog | null>(null);
  /** Why the lists could not be read; a read that works clears it. */
  const [error, setError] = useState<{ reason: unknown } | null>(null);
  /**
   * What the person last asked for and did not get (a switch, a delete, a run).
   * It shows above whichever pane is on screen and stays until they dismiss it
   * or the same thing works: a refresh of the lists does not take it away.
   */
  const [failure, setFailure] = useState<{
    action: string;
    text: string;
  } | null>(null);
  /** Counts saves, so only the answer to the latest one is taken. */
  const saves = useRef(0);
  const workspaceRef = useRef<HTMLDivElement>(null);
  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const single = narrow || expanded;

  const failed = useCallback(
    (action: string, what: string) => (reason: unknown) =>
      setFailure({
        action,
        text: `${what} ${reason instanceof Error ? reason.message : String(reason)}`,
      }),
    [],
  );
  /** `action` worked, so what it failed with before no longer stands. */
  const worked = useCallback(
    (action: string) =>
      setFailure((current) => (current?.action === action ? null : current)),
    [],
  );
  /** For what the open pane does when asked: a new run, choosing a folder. */
  const fail = useCallback(
    (reason: unknown) => failed("pane", "That did not work.")(reason),
    [failed],
  );
  /**
   * For what the open pane reads by itself: a run, an Automation's runs, the
   * projects. Those reads repeat whenever the Workspace changes, so one that
   * failed says so only until the same read works.
   */
  const read = useCallback<ReportRead>(
    (what, failure) => {
      if (failure) failed(`read ${what}`, "That did not work.")(failure.reason);
      else worked(`read ${what}`);
    },
    [failed, worked],
  );
  const load = useCallback(() => {
    const saved = saves.current;
    return Promise.all([
      automationsClient.automations(),
      automationsClient.agents(),
      automationsClient.allRuns(),
    ]).then(
      ([foundAutomations, foundAgents, foundRuns]) => {
        // Read before a save that has been made since: it would put the old
        // definition back under the editor. The save's own change reads again.
        if (saved === saves.current) {
          setAutomations((prev) => keepUnchanged(prev, foundAutomations));
          setAgents((prev) => keepUnchanged(prev, foundAgents));
        }
        setRuns((prev) => keepUnchanged(prev, foundRuns));
        setError(null);
      },
      (reason: unknown) => setError({ reason }),
    );
  }, []);
  useEffect(() => void load(), [load]);
  const [workspaceStatuses, setWorkspaceStatuses] =
    useState<ProjectStatusColumn[]>();
  const loadWorkspaceStatuses = useCallback(() => {
    void client.workspaceStatusColumns().then(
      (found) => setWorkspaceStatuses((prev) => keepUnchanged(prev, found)),
      () => {
        // Keep the last catalog when a read fails.
      },
    );
  }, []);
  useEffect(loadWorkspaceStatuses, [loadWorkspaceStatuses]);
  /** The projects, read only when a trigger names a status, to say which. */
  const [projects, setProjects] = useState<Project[]>([]);
  const namesStatus =
    automations?.some(
      ({ trigger }) =>
        trigger?.kind === "status_changed" && trigger.to_project_status,
    ) ?? false;
  const readProjects = useCallback(() => {
    if (namesStatus)
      void client.listProjects().then(
        (found) => setProjects((prev) => keepUnchanged(prev, found)),
        () => {
          // The row can still say the exact Workspace status when it is known.
        },
      );
  }, [namesStatus]);
  useEffect(readProjects, [readProjects]);
  // A status renamed elsewhere is named again, too.
  useOnWorkspaceChange(() => {
    void load();
    readProjects();
    loadWorkspaceStatuses();
  });
  const asked = openRun?.id;
  const askedKey = openRun?.key;
  const opened = useEffectEvent(() => onRunOpened?.());
  useEffect(() => {
    if (!asked) return;
    void Promise.all([
      automationsClient.run(asked),
      automationsClient.automations(),
    ])
      .then(
        ([found, listed]) => {
          // Asked for from the list of every run, it opens beside that list;
          // from anywhere else, inside its Automation. A run whose Automation
          // was deleted has only the list of every run to open in.
          const kept = listed.some((item) => item.id === found.automation_id);
          setTab((current) =>
            current === "runs" || !kept ? "runs" : "automations",
          );
          setExpanded(false);
          setOpenIds((current) => ({
            ...current,
            ...(kept && { automations: found.automation_id }),
            runs: found.id,
          }));
          setRun(kept ? found.id : null);
        },
        failed("open-run", "That run could not be opened."),
      )
      .finally(opened);
  }, [asked, askedKey, failed]);

  const [shownAsk, setShownAsk] = useState<number | null>(null);
  if (asking && asking.key !== shownAsk) {
    setShownAsk(asking.key);
    setTab("automations");
    setExpanded(false);
    setRun(null);
    setOpenIds((current) => ({ ...current, automations: asking.id }));
    if (asking.id.startsWith("step:")) setStepsOpen(true);
  }
  const automationOpened = useEffectEvent(() => onAutomationOpened?.());
  useEffect(() => {
    if (asking) automationOpened();
  }, [asking]);

  const openId = openIds[tab];
  const automationList = useRef<HTMLUListElement>(null);
  const groups = useMemo(() => libraryGroups(automations ?? []), [automations]);
  const runsByAutomation = useMemo(() => {
    const map = new Map<string, AutomationRunSummary>();
    if (!runs) return map;
    for (const item of runs) {
      const active = item.status === "queued" || item.status === "running";
      const existing = map.get(item.automation_id);
      if (!existing) {
        map.set(item.automation_id, {
          latest: item,
          hasActive: active,
          needsYou: item.needs_you,
        });
      } else {
        if (active) existing.hasActive = true;
        if (item.needs_you) existing.needsYou = true;
      }
    }
    return map;
  }, [runs]);
  const automationFocus = useGroupedListFocus(
    automationList,
    (groups?.flatMap((group) => group.automations) ?? automations ?? []).map(
      (automation) => automation.id,
    ),
    "list-move",
    openIds.automations ?? undefined,
  );
  const returningToAutomation = useRef<string | null>(null);
  useLayoutEffect(() => {
    const id = returningToAutomation.current;
    if (tab !== "automations" || openId || !id) return;
    returningToAutomation.current = null;
    Array.from(
      automationList.current?.querySelectorAll<HTMLButtonElement>(
        "[data-automation-id]",
      ) ?? [],
    )
      .find((row) => row.dataset.automationId === id)
      ?.focus();
  }, [openId, tab]);
  const setOpenId = (id: string | null) => {
    setRun(null);
    // What failed in the pane that was open is not about the next one.
    setFailure(null);
    setOpenIds((current) => ({ ...current, [tab]: id }));
  };
  const openAgent =
    tab === "agents" ? agents?.find((a) => a.id === openId) : undefined;
  const openAutomation =
    tab === "automations"
      ? automations?.find((a) => a.id === openId)
      : undefined;
  const openStep =
    tab === "automations"
      ? stepStarts.find((step) => stepStartId(step) === openId)
      : undefined;
  const listedRun = tab === "runs" ? openId : null;
  const returningToRun = useRef<string | null>(null);
  useLayoutEffect(() => {
    const id = returningToRun.current;
    if (listedRun || !id) return;
    returningToRun.current = null;
    const rows =
      workspaceRef.current?.querySelectorAll<HTMLButtonElement>(
        "[data-run-id]",
      );
    Array.from(rows ?? [])
      .find((row) => row.dataset.runId === id)
      ?.focus();
  }, [listedRun]);
  /** The page's run navigation; without it (the view alone) the run opens here. */
  const navigate = use(RunNavigation);
  const openListedRun = (id: string) => (navigate ?? setOpenId)(id);
  const close = () => {
    returningToRun.current = listedRun;
    returningToAutomation.current = openAutomation?.id ?? null;
    setExpanded(false);
    setOpenId(null);
  };
  const paneProps = {
    expanded,
    single,
    onExpand: () => setExpanded(true),
    onReturn: () => {
      // Expanded returns to the split; a narrow window returns to the list.
      if (expanded) setExpanded(false);
      else close();
    },
    onClose: close,
  };

  const addAgent = (settings?: AutomationAgentSettings) =>
    automationsClient.createAgent(settings).then((agent) => {
      setAgents((current) => [agent, ...(current ?? [])]);
      return agent;
    });
  const createAgent = () =>
    addAgent().then(
      (agent) => {
        worked("new-agent");
        setTab("agents");
        setOpenIds((current) => ({ ...current, agents: agent.id }));
      },
      failed("new-agent", "The agent could not be made."),
    );
  /** From a run whose agent failed, to that agent in the Agents list. */
  const editAgent = (id: string) => {
    setTab("agents");
    setRun(null);
    setFailure(null);
    setOpenIds((current) => ({ ...current, agents: id }));
  };
  /** Saves the agent and resolves to it as it is then stored. */
  const saveAgent = (id: string, settings: AutomationAgentSettings) => {
    const save = ++saves.current;
    const saved = automationsClient.updateAgent(id, settings);
    void saved.then(
      (agent) => {
        // An earlier save's answer would undo what was typed since, or clear
        // the failure of a later save answered before it.
        if (save !== saves.current) return;
        worked("save-agent");
        setAgents(
          (current) =>
            current?.map((item) => (item.id === id ? agent : item)) ?? null,
        );
      },
      failed(
        "save-agent",
        "Your last change to the agent was not saved; change it again to retry.",
      ),
    );
    return saved;
  };
  const deleteAgent = (id: string) =>
    automationsClient.deleteAgent(id).then(
      () => {
        worked("delete-agent");
        setAgents((current) => current?.filter((a) => a.id !== id) ?? null);
        if (openIds.agents === id)
          setOpenIds((current) => ({ ...current, agents: null }));
      },
      failed("delete-agent", "The agent could not be deleted."),
    );

  const putAutomation = (saved: Automation) =>
    setAutomations(
      (current) =>
        current?.map((item) => (item.id === saved.id ? saved : item)) ?? null,
    );
  /** Lists a new Automation first and opens it. */
  const added = (created: Promise<Automation>) =>
    created.then(
      (automation) => {
        worked("new-automation");
        setAutomations((current) => [automation, ...(current ?? [])]);
        setTab("automations");
        // As setOpenId does: the run and what failed belonged to the pane before.
        setRun(null);
        setFailure(null);
        setOpenIds((current) => ({ ...current, automations: automation.id }));
      },
      failed("new-automation", "The Automation could not be made."),
    );
  const createAutomation = () => added(automationsClient.createAutomation());
  /**
   * Saves an edit and resolves to the Automation as it is then stored. The
   * editor that made the edit keeps it and says so when the save fails.
   */
  const saveAutomation = (
    id: string,
    definition: AutomationDefinition,
    typing: boolean,
  ) => {
    const save = ++saves.current;
    const saved = automationsClient.updateAutomation(id, definition, typing);
    // An earlier save's answer would undo what was typed since.
    void saved.then(
      (automation) => save === saves.current && putAutomation(automation),
      () => undefined,
    );
    return saved;
  };
  const setEnabled = (id: string, enabled: boolean) =>
    automationsClient.setAutomationEnabled(id, enabled).then(
      (saved) => {
        putAutomation(saved);
        worked("switch");
      },
      failed(
        "switch",
        enabled
          ? "It could not be switched on."
          : "It could not be switched off.",
      ),
    );
  const stopAndTurnOff = (id: string) =>
    automationsClient.stopAndTurnOff(id).then(
      (saved) => {
        putAutomation(saved);
        worked("switch");
      },
      failed("switch", "It could not be stopped and switched off."),
    );
  const deleteAutomation = (id: string) =>
    automationsClient.deleteAutomation(id).then(
      () => {
        setAutomations(
          (current) => current?.filter((a) => a.id !== id) ?? null,
        );
        // Deleted from its row while another is open: that one stays open.
        if (openIds.automations === id) close();
      },
      failed("delete", "The Automation could not be deleted."),
    );

  /** An Automation's runs that are queued or running, as the core has them now. */
  const activeRuns = (id: string) =>
    automationsClient
      .runs(id)
      .then((all) =>
        all.filter(
          (item) => item.status === "queued" || item.status === "running",
        ),
      );
  /** Turn off or Delete from a row: runs in progress make it a question. */
  const askFromRow = (automation: Automation, kind: "turn-off" | "delete") =>
    void activeRuns(automation.id).then(
      (active) => {
        if (kind === "delete") setRowDialog({ kind, automation, active });
        else if (active.length > 0) setRowDialog({ kind, automation, active });
        else void setEnabled(automation.id, false);
      },
      failed(kind === "delete" ? "delete" : "switch", "That did not work."),
    );

  // The steps that start by themselves are listed with the Automations, so the
  // page is not empty, or counted, before both are known.
  const listed =
    automations &&
    (automations.length > 0 || stepRead.value || stepRead.failure)
      ? automations.length + stepStarts.length
      : undefined;
  const count = tab === "automations" ? listed : { agents, runs }[tab]?.length;
  const empty = count === 0;
  const needsYou = runs?.some((run) => run.needs_you);
  const copy = emptyCopy(tab === "runs" ? "automation-runs" : tab);
  const emptyList = (
    <EmptyState
      icon={
        tab === "automations" ? (
          <Workflow />
        ) : tab === "agents" ? (
          <Bot />
        ) : (
          <History />
        )
      }
      title={copy.title}
      description={copy.sentence}
    />
  );
  const examples = (
    <div
      className="auto-starters"
      role="group"
      aria-label="Start from an example"
    >
      <div {...enter(2)}>
        <p className="auto-starters-label">Start from an example</p>
      </div>
      {EXAMPLES.map(({ example, icon: Icon, title, sub }, index) => (
        <div key={example} {...enter(index + 3)}>
          <button
            type="button"
            className="auto-starter"
            onClick={() => void added(automationsClient.createExample(example))}
          >
            <Icon size={16} aria-hidden />
            <span className="auto-starter-title">{title}</span>
            <span className="auto-starter-sub">{sub}</span>
            <ArrowRight size={16} aria-hidden />
          </button>
        </div>
      ))}
    </div>
  );
  const onOpenRow = useSteady((id: string) => setOpenId(id));
  const onSetRowEnabled = useSteady(
    (automation: Automation, enabled: boolean) =>
      enabled
        ? void setEnabled(automation.id, true)
        : askFromRow(automation, "turn-off"),
  );
  const onRenameRow = useSteady((automation: Automation) =>
    setRowDialog({
      kind: "rename",
      automation,
      name: automation.name,
    }),
  );
  const onDuplicateRow = useSteady(
    (id: string) => void added(automationsClient.duplicateAutomation(id)),
  );
  const onDeleteRow = useSteady((automation: Automation) =>
    askFromRow(automation, "delete"),
  );
  const automationRow = (automation: Automation) => {
    const summary = runsByAutomation.get(automation.id);
    return (
      <AutomationRow
        key={automation.id}
        automation={automation}
        latest={summary?.latest}
        stopsRuns={summary?.hasActive ?? false}
        selected={automation.id === openId}
        projects={projects}
        workspaceStatuses={workspaceStatuses}
        workflow={workflow}
        roving={automationFocus.item(automation.id)}
        onOpen={onOpenRow}
        onSetEnabled={onSetRowEnabled}
        onRename={onRenameRow}
        onDuplicate={onDuplicateRow}
        onDelete={onDeleteRow}
      />
    );
  };

  const listPane = (
    <section
      className="ticket-list chat-pane auto-list-pane"
      data-empty={empty || undefined}
      aria-label={TAB_NAMES[tab].list}
    >
      <div className="auto-list-head" {...enter(0)}>
        <PaneHeader
          title={TAB_NAMES[tab].title}
          titleControl={(title) => (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button variant="ghost" size="sm">
                  <span className="truncate">{title}</span>
                  <DesktopIcon name="ChevronDown" size={14} />
                  {needsYou && (
                    <>
                      <StatusDot tone="attention" size={6} />
                      <span className="sr-only">, a run needs you</span>
                    </>
                  )}
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuRadioGroup
                  value={tab}
                  onValueChange={(next) => {
                    setTab(next as Tab);
                    setRun(null);
                    setExpanded(false);
                  }}
                >
                  {Object.entries(TAB_NAMES).map(([value, { title }]) => {
                    const Icon =
                      value === "agents"
                        ? Bot
                        : value === "runs"
                          ? History
                          : Workflow;
                    return (
                      <DropdownMenuRadioItem key={value} value={value}>
                        <Icon aria-hidden="true" />
                        {title}
                        {value === "runs" && needsYou && (
                          <>
                            <StatusDot tone="attention" size={6} />
                            <span className="sr-only">, a run needs you</span>
                          </>
                        )}
                      </DropdownMenuRadioItem>
                    );
                  })}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
          count={
            count !== undefined && (
              <>
                <Count>{count}</Count>
                <span className="sr-only">
                  {" "}
                  {TAB_NAMES[tab].title.toLowerCase()}
                </span>
              </>
            )
          }
          actions={
            tab === "agents" ? (
              <IconButton label="New agent" onClick={() => void createAgent()}>
                <DesktopIcon name="SquarePen" size={15} />
              </IconButton>
            ) : (
              tab === "automations" && (
                <IconButton
                  label="New Automation"
                  onClick={() => void createAutomation()}
                >
                  <DesktopIcon name="SquarePen" size={15} />
                </IconButton>
              )
            )
          }
        />
      </div>
      {error && count === undefined && (
        <FailureState
          failure={describeFailure(error.reason, `load ${tab}`)}
          onRetry={() => void load()}
        />
      )}
      {error && count !== undefined && (
        <div className="chat-list-alert">
          <Alert tone="error" size="compact">
            <AlertDescription>{String(error.reason)}</AlertDescription>
          </Alert>
        </div>
      )}
      {empty &&
        (tab === "automations" && narrow ? (
          <div className="auto-empty auto-start">
            <div {...enter(1)}>{emptyList}</div>
            {examples}
          </div>
        ) : (
          <div {...enter(1)}>{emptyList}</div>
        ))}
      {tab === "runs" ? (
        !empty &&
        (runs ? (
          <AllRunsList runs={runs} openId={listedRun} onOpen={openListedRun} />
        ) : (
          !error && <LoadingRows kind="side" label="Loading runs" />
        ))
      ) : tab === "automations" ? (
        <>
          <ul
            ref={automationList}
            className="chat-rows"
            aria-label="Automations"
            {...(!empty && enter(1))}
          >
            {groups
              ? groups.map((group) => (
                  <li key={group.label}>
                    <section aria-label={group.label}>
                      <h3 className="auto-group">
                        {group.label}
                        <span className="auto-group-count">
                          {group.automations.length}
                        </span>
                      </h3>
                      <ul aria-label={`Automations, ${group.label}`}>
                        {group.automations.map(automationRow)}
                      </ul>
                    </section>
                  </li>
                ))
              : automations?.map(automationRow)}
          </ul>
          <StepStartsList
            steps={stepStarts}
            selected={openId}
            onOpen={setOpenId}
            open={stepsOpen}
            onOpenChange={setStepsOpen}
          />
        </>
      ) : (
        <>
          <ul
            className="chat-rows"
            aria-label="Agents"
            {...(!empty && enter(1))}
          >
            {agents?.map((agent) => (
              <li key={agent.id}>
                <Item asChild variant="navigator">
                  <button
                    type="button"
                    className="chat-row"
                    data-automation-agent={agent.id}
                    aria-current={agent.id === openId ? "true" : undefined}
                    onClick={() => setOpenId(agent.id)}
                  >
                    <span className="chat-row-mark">
                      <DesktopIcon name="Bot" size={15} />
                    </span>
                    <Tooltip
                      overflowOnly
                      content={agent.name.trim() || "New agent"}
                    >
                      <span className="chat-row-title">
                        {agent.name.trim() || "New agent"}
                      </span>
                    </Tooltip>
                    <span className="chat-row-time" />
                    <span className="chat-row-sub">
                      <span>
                        {harnessCatalog.find(
                          (entry) => entry.id === agent.harness,
                        )?.name ?? agent.harness}
                      </span>
                    </span>
                  </button>
                </Item>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
  const detailPane = openAgent ? (
    <AgentForm
      key={openAgent.id}
      agent={openAgent}
      {...paneProps}
      onSave={(settings) => saveAgent(openAgent.id, settings)}
      onDelete={() => void deleteAgent(openAgent.id)}
    />
  ) : openAutomation ? (
    <AutomationEditor
      workflow={workflow}
      key={openAutomation.id}
      automation={openAutomation}
      agents={agents ?? []}
      {...paneProps}
      needsYou={runsByAutomation.get(openAutomation.id)?.needsYou ?? false}
      openRun={run}
      onOpenRun={setRun}
      onEditAgent={editAgent}
      onChange={(definition, typing) =>
        saveAutomation(openAutomation.id, definition, typing)
      }
      onSetEnabled={(enabled) => void setEnabled(openAutomation.id, enabled)}
      onStopAndTurnOff={() => void stopAndTurnOff(openAutomation.id)}
      onDuplicate={() =>
        void added(automationsClient.duplicateAutomation(openAutomation.id))
      }
      onDelete={() => void deleteAutomation(openAutomation.id)}
      onCreateAgent={addAgent}
      onSaveAgent={saveAgent}
      onDeleteAgent={(id) => void deleteAgent(id)}
      onFail={fail}
      onRead={read}
    />
  ) : openStep ? (
    <StepStartPane
      key={openStep.step_id}
      step={openStep}
      busy={stepSwitch.busy}
      onSwitch={(on) => stepSwitch.set([openStep], on)}
      onClose={close}
    />
  ) : listedRun ? (
    <RunView
      workflow={workflow}
      key={listedRun}
      id={listedRun}
      automationName={
        runs?.find((run) => run.id === listedRun)?.automation_name.trim() ||
        "New Automation"
      }
      agents={agents ?? []}
      {...paneProps}
      onBack={close}
      onOpenRun={openListedRun}
      onEditAgent={editAgent}
      onRead={read}
    />
  ) : (
    <section
      className="ticket-detail chat-pane auto-detail-pane"
      aria-label={
        tab === "agents"
          ? "No agent open"
          : tab === "runs"
            ? "No run open"
            : "No Automation open"
      }
    >
      {empty && tab === "automations" ? (
        <div className="auto-empty auto-start">
          <div {...enter(1)}>
            <EmptyState
              icon={<Workflow />}
              title="Let agents act on tickets for you"
              description="Run a sequence of steps when a ticket changes, on a schedule, or whenever you choose."
            />
          </div>
          {!narrow && examples}
        </div>
      ) : (
        <div className="auto-no-selection">
          <DesktopIcon
            name={
              tab === "runs" ? "History" : tab === "agents" ? "Bot" : "Workflow"
            }
            size="inherit"
          />
          <p>
            {tab === "runs"
              ? "Select a run to see its steps and timeline."
              : tab === "agents"
                ? "Select an agent to see its settings."
                : "Select an Automation to see its steps and runs."}
          </p>
        </div>
      )}
    </section>
  );
  const open = openAgent ?? openAutomation ?? openStep ?? listedRun;
  return (
    <div ref={workspaceRef} className="plan-workspace" data-own-entrance="">
      {stepSwitch.question}
      <AutomationRowDialogs
        dialog={rowDialog}
        onChange={setRowDialog}
        onRename={(automation, name) =>
          saveAutomation(
            automation.id,
            { ...definitionOf(automation), name },
            false,
          )
        }
        onStopAndTurnOff={async (automation) => {
          const saved = await automationsClient.stopAndTurnOff(automation.id);
          putAutomation(saved);
          worked("switch");
        }}
        onDelete={async (automation) => {
          await automationsClient.deleteAutomation(automation.id);
          setAutomations(
            (current) => current?.filter((a) => a.id !== automation.id) ?? null,
          );
          if (openIds.automations === automation.id) close();
        }}
      />
      {failure && (
        <div className="auto-failure">
          <Alert size="compact" tone="error">
            <AlertDescription>{failure.text}</AlertDescription>
            <AlertActions>
              <Button
                variant="outline"
                size="sm"
                onClick={() => setFailure(null)}
              >
                Dismiss
              </Button>
            </AlertActions>
          </Alert>
        </div>
      )}
      <div
        className="ticket-workspace chats-workspace"
        data-single={single ? (open ? "detail" : "list") : undefined}
      >
        <ResizablePanelGroup orientation="horizontal" disabled={single}>
          <ResizablePanel
            id="chat-list"
            minSize={300}
            defaultSize={300}
            aria-hidden={single && !!open ? true : undefined}
          >
            {listPane}
          </ResizablePanel>
          <ResizableHandle
            aria-label="Resize list"
            aria-hidden={single || undefined}
          />
          <ResizablePanel
            id="chat-detail"
            minSize={480}
            style={PANEL_STYLE}
            aria-hidden={single && !open ? true : undefined}
          >
            <WorkspaceStatusColumns value={workspaceStatuses}>
              {detailPane}
            </WorkspaceStatusColumns>
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>
    </div>
  );
}
