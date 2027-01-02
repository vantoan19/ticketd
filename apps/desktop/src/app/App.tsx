import { TicketMoveProvider } from "@/features/workflow/TicketMoveReview";
import { planningClient, todayClient } from "@/lib/api/today";
import { TodayQueueHint } from "@/features/today/TodayQueueHint";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  TodayMenusContext,
  TodayWorkNavigation,
} from "@/features/today/today-context";
import {
  ARTIFACTS_PLACE_KEY,
  freshArtifactsPlace,
} from "@/features/artifacts/artifacts-place";
import { SaveAsArtifactProvider } from "@/features/artifacts/SaveAsArtifactProvider";
import { windowQuittingEvent } from "@/lib/api/window";
import { ticketUnavailable } from "@/features/tickets/ticket-availability";
import type { ProjectSourceSetup } from "@/features/projects/ConnectProjectSource";
import { LazyProjectFormDialog as ProjectFormDialog } from "@/features/projects/LazyProjectFormDialog";
import { requestInboxAction } from "@/features/tickets/inbox-commands";
import type { TriageSelection } from "@/features/tickets/inbox-triage-context";
import { InboxTriageProvider } from "@/features/tickets/InboxTriageProvider";
import { requestTicketUpdate } from "@/features/tickets/activity-composer-request";
import { workspaceClient, type WorkspaceInfo } from "@/lib/api/workspace";
import {
  TicketCommandContext,
  ticketCommandActions,
  type TicketCommandScope,
} from "@/lib/ticket-command-actions";
import { keepWebviewInStep } from "@/lib/webview-scale";
import { setReportedRoute } from "@/lib/error-report";
import { usePageZoom } from "./use-page-zoom";
import { useResponsiveNavigationFocus } from "./use-responsive-navigation-focus";
import { PageZoomStatus } from "./PageZoomStatus";
import { PluginFolderRequest } from "@/features/settings/plugins/PluginFolderRequest";
import { PausePluginFolderRequests } from "@/features/settings/plugins/plugin-folder-request-pause";
import { ExtensionRequest } from "@/features/settings/sources/ExtensionRequest";
import { SourceShutdownNotice } from "./SourceShutdownNotice";
import { useCommandKeys, type GoTo } from "./use-command-keys";
import { useContextMenuGuard } from "./use-context-menu-guard";
import {
  ContextGraphNavigation,
  DocumentNavigation,
  PlanNavigation,
  WhiteboardNavigation,
  ProjectNavigation,
} from "@/features/documents/navigation";
import type { DocumentCommands } from "@/features/documents/Documents";
import { ArtifactLinks } from "@/features/artifacts/organize/ArtifactLinks";
import {
  artifactRecord,
  type ArtifactTarget,
} from "@/features/artifacts/organize/artifact-record";
import { DOCUMENTS_PLACE_KEY } from "@/features/documents/documents-place";
import {
  FILES_PLACE_KEY,
  freshFilesPlace,
} from "@/features/attachments/files-place";
import type { AttachmentCommands } from "@/features/attachments/AttachmentLibrary";
import { useNoteLink } from "@/features/whiteboards/use-note-link";
import { SCRATCHPAD_BOARD_ID, TRASH } from "@/features/whiteboards/constants";
import { sourceSettingsPageId } from "@/features/settings/sources/source-rows";
import {
  initialSettingsPage,
  navSectionOf,
  resolveSettingsPage,
  type LegacySettingsPageId,
  type SettingsPageId,
  type SettingsSectionId,
} from "@/features/settings/settings-routes";
import { SettingsStateProvider } from "@/features/settings/settings-state";
import {
  client,
  preloadClientLazy,
  type ContextGraph as GraphData,
} from "@/lib/api/client";
import { countsClient, type SidebarCounts } from "@/lib/api/counts";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import { workingRows } from "@/features/today/today-working-model";
import { InboxAttentionProvider } from "@/features/tickets/inbox-attention";
import { LazyTicketPage } from "@/features/tickets/LazyTicketPage";
import { LazyTicketDetails } from "@/features/tickets/LazyTicketDetails";
import { LazySplitTicketWorkspace } from "@/features/tickets/LazySplitTicketWorkspace";
import {
  setNewTicketHandler,
  type NewTicketSeed,
} from "@/features/tickets/new-ticket-request";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import { useQuickCaptureBridge } from "@/features/quick-capture/use-quick-capture-bridge";
import { useBulkEdit } from "@/features/tickets/useBulkEdit";
import {
  LazyPlanWorkspaceShell,
  TicketWorkspaceView,
} from "@/features/tickets/TicketWorkspaceView";
import {
  WorkspaceSidebar,
  type View,
} from "@/components/layout/WorkspaceSidebar";
import {
  destinationName,
  useNavigation,
  WORKSPACE_GRAPH,
  type Place,
} from "./navigation";
import { useHistoryKeys } from "./use-history-keys";
import {
  ALL_TICKETS,
  ticketScopeKey,
  ticketScopeOf,
} from "@/features/tickets/tickets-place";
import { useReminderNotifications } from "@/features/tickets/useReminderNotifications";
import {
  rememberOpened,
  setPreference,
  usePreferences,
  useSidebarFolded,
  useThemeSync,
} from "@/lib/preferences";
import { useInputModality } from "@/lib/input-modality";
import { SidebarProvider } from "@/components/ui/sidebar";
import { useSidebarLists } from "@/components/layout/use-sidebar-lists";
import { restoreSidebarOffset } from "@/components/layout/sidebar-scroll";
import { useWorkspaceScope } from "@/lib/workspace-change";
import { ReturnCrumb, ShellSlotProvider } from "@/components/ui/list-header";
import { NarrowNav } from "@/components/layout/NarrowNav";
import { pageCommands } from "./page-commands";
import { useSteady } from "@/lib/steady";
import { SteadyProvider } from "@/lib/SteadyProvider";
import { Kept } from "@/components/layout/Kept";
import { useVisited } from "@/hooks/use-visited";
import { ViewRegion } from "@/components/layout/ViewRegion";
import { launch } from "@/components/layout/launch";
import { hadStaticLaunchFrame } from "@/lib/startup-frame";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ScratchMoveHost } from "@/features/tabs/browser/ScratchMoveHost";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { UpdatesProvider } from "@/features/updates/UpdatesProvider";
import { UpdatePrompt } from "@/features/updates/UpdatePrompt";
import {
  StatusLineBoundary,
  StatusLineRegion,
} from "@/components/ui/status-line";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type ContextType,
  type ReactNode,
} from "react";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { matchesShortcut } from "@/lib/shortcuts";
import {
  WorkspaceReads,
  keepUnchanged,
  useRead,
  useReplaced,
} from "@/lib/workspace-reads";
import {
  WorkspaceFieldColumns,
  workspaceFieldColumnsRead,
} from "@/features/tickets/workspace-fields";
import {
  WorkspaceStatusColumns,
  workspaceStatusColumnsRead,
} from "@/features/tickets/workspace-statuses";
import { useTicketChanged } from "@/features/tickets/open-ticket/changed";
import { useTicketRecord } from "@/features/tickets/open-ticket/use-ticket-record";
import {
  openAgentPicker,
  ticketProperties,
  useAgentPicking,
  useNewAgentWanted,
} from "@/features/tickets/agent-picking";
import { useIsMobile } from "@/hooks/use-mobile";
import {
  SourceActivityContext,
  type SourceActivity,
} from "@/features/tickets/source-activity";
import { ExitDialog } from "@/features/sync/ExitDialog";
import { RestorePointsProvider } from "@/features/backups/RestorePointsProvider";
import { SyncStatusProvider } from "@/features/sync/SyncStatusProvider";
import { useSyncNavigation } from "@/features/sync/sync-status";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  SettingsNavigation,
  ViewNavigation,
  type NavigateSettings,
  type SettingsTarget,
  type SourceControlTarget,
} from "@/lib/settings-navigation";
import type { SyncProvider } from "@/lib/sync-api";
import {
  SetupActionsContext,
  type SetupActions,
} from "@/features/setup/setup-actions";
import {
  DraftRecoveryGate,
  useDraftRecovery,
  useDraftRecoveryGeneration,
  useDraftRecoveryNotices,
} from "@/lib/draft-recovery-context";
import { useStatusLine } from "@/components/ui/use-status-line";
import { WorkspaceNotice } from "./WorkspaceNotice";
import { useBandContinuity } from "./use-band-continuity";
import { BandSlot, WorkspaceBand } from "./WorkspaceBand";
import { workspaceMessages } from "./workspace-messages";
import {
  clearWorkspaceFailure,
  getWorkspaceFailure,
  editingBlockedReason,
  useWorkspaceState,
} from "@/lib/workspace-state";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { createRecordTabExtension } from "@/features/tabs/record-tab-extension";
import { useRunningTerminalOwners } from "@/features/tabs/use-running-terminal-owners";
import {
  useMainObjectTabs,
  type MainObjectTabsExtensions,
} from "@/features/tabs/main-object-tabs-context";
import type { RecordTabTarget } from "@/features/tabs/record-tab-navigation";
import { useNativeTabsShortcut } from "@/features/tabs/native-tabs-shortcut";
import { loadExtendedGlyphs } from "@/lib/desktop-glyph";
import { ChatPresentationVisible } from "@/features/chats/chat-presentation-visible";
import {
  agentRouteKey,
  agentRouteOf,
  type AgentRoute,
} from "@/features/agents/route";
import { ChatFeatureWhileShown } from "@/features/chats/ChatFeatureWhileShown";
import {
  AutomationNavigation,
  RunNavigation,
} from "@/features/automations/navigation";
import {
  WorkflowNavigation,
  type NavigateWorkflow,
  type StatusFlowIntent,
  type WorkflowTab,
  type WorkflowDestination,
} from "@/features/workflow/navigation";
import { useAutomationNotifications } from "@/features/automations/useAutomationNotifications";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { lazyView, type PreloadableView } from "./lazy-view";
import { usePreparedView } from "./use-prepared-view";

// Each view behind the view switch loads on its first visit; the likely next
// ones load while idle after the first paint (PREFETCHED).
const CommandPalette = lazyView(() =>
  import("./CommandPalette").then((module) => module.CommandPalette),
);
const LazyProjectRemoteNote = lazyView(() =>
  import("@/features/projects/ProjectRemoteNote").then(
    (module) => module.ProjectRemoteNote,
  ),
);
const LazyAgentPickerHost = lazyView(() =>
  import("@/features/tickets/AgentPicker").then(
    (module) => module.AgentPickerHost,
  ),
);

function DeferredAgentPickerHost({
  newAgent,
  refresh,
}: {
  newAgent: () => void;
  refresh: () => Promise<void>;
}) {
  const picking = useAgentPicking();
  const wanted = useNewAgentWanted();
  const mounted = useVisited(picking !== null || wanted);
  if (!mounted) return null;
  return <LazyAgentPickerHost newAgent={newAgent} refresh={refresh} />;
}
const ContextGraph = lazyView(() =>
  Promise.all([
    import("@/features/documents/ContextGraph"),
    preloadClientLazy(),
  ]).then(([module]) => module.ContextGraph),
);
const WorkspaceGraph = lazyView(() =>
  Promise.all([
    import("@/features/documents/WorkspaceGraph"),
    preloadClientLazy(),
  ]).then(([module]) => module.WorkspaceGraph),
);
const Documents = lazyView(() =>
  import("@/features/documents/Documents").then((module) => module.Documents),
);
const ArtifactsPage = lazyView(() =>
  import("@/features/artifacts/ArtifactsPage").then(
    (module) => module.ArtifactsPage,
  ),
);
const AttachmentLibrary = lazyView(() =>
  import("@/features/attachments/AttachmentLibrary").then(
    (module) => module.AttachmentLibrary,
  ),
);
const Whiteboards = lazyView(() =>
  import("@/features/whiteboards/Whiteboards").then(
    (module) => module.Whiteboards,
  ),
);
const ChatTabStage = lazyView(() =>
  import("@/features/chats/ChatTabStage").then((module) => module.ChatTabStage),
);
const renderChatTab: NonNullable<
  NonNullable<NonNullable<MainObjectTabsExtensions["stageRenderers"]>>["chat"]
> = ({ owner, tab, active, store }) =>
  // Only the tab on screen is mounted: a hidden Chat holds no keys or layers.
  tab.kind === "chat" && active ? (
    <ChatTabStage
      tab={tab}
      store={store}
      boardName={owner.label ?? "Board"}
      {...(owner.kind === "board" && { boardId: owner.id })}
    />
  ) : null;
const Today = lazyView(() =>
  import("@/features/today/Today").then((module) => module.Today),
);
const Inbox = lazyView(() =>
  import("@/features/tickets/Inbox").then((module) => module.Inbox),
);
const SettingsView = lazyView(() =>
  import("@/features/settings/SettingsView").then(
    (module) => module.SettingsView,
  ),
);
const SettingsNav = lazyView(() =>
  import("@/features/settings/SettingsNav").then(
    (module) => module.SettingsNav,
  ),
);
const PlanList = lazyView(() =>
  import("@/features/plans/PlanList").then((module) => module.PlanList),
);
const Projects = lazyView(() =>
  import("@/features/projects/Projects").then((module) => module.Projects),
);
const ConnectProjectSource = lazyView(() =>
  import("@/features/projects/ConnectProjectSource").then(
    (module) => module.ConnectProjectSource,
  ),
);
const AgentsView = lazyView(() =>
  import("@/features/agents/AgentsView").then((module) => module.AgentsView),
);
const WorkflowPage = lazyView(() =>
  import("@/features/workflow/WorkflowPage").then(
    (module) => module.WorkflowPage,
  ),
);
const AutomationsView = lazyView(() =>
  import("@/features/automations/AutomationsView").then(
    (module) => module.WorkspaceAutomationsView,
  ),
);
const CreateTicketDialog = lazyView(() =>
  import("@/features/tickets/CreateTicketDialog").then(
    (module) => module.CreateTicketDialog,
  ),
);
const NewPlanDialog = lazyView(() =>
  import("@/features/plans/NewPlanDialog").then(
    (module) => module.NewPlanDialog,
  ),
);
const ChatsView = lazyView(() =>
  import("@/features/chats/ChatsView").then((module) => module.ChatsView),
);
const StartPage = lazyView(() =>
  import("@/features/templates/StartPage").then((module) => module.StartPage),
);
const FirstRunGuide = lazyView(() =>
  import("@/features/tickets/FirstRunGuide").then(
    (module) => module.FirstRunGuide,
  ),
);
const TIER1_PREFETCH: readonly PreloadableView[] = [
  LazySplitTicketWorkspace,
  LazyTicketDetails,
  LazyTicketPage,
  CommandPalette,
  CreateTicketDialog,
  Today,
];
const PREFETCH_GAP_MS = 150;

function viewsForDestination(
  view: View,
  graphOrigin: string | null,
): readonly PreloadableView[] {
  if (graphOrigin !== null) {
    return [graphOrigin === WORKSPACE_GRAPH ? WorkspaceGraph : ContextGraph];
  }
  switch (view) {
    case "settings":
      return [SettingsView, SettingsNav];
    case "artifacts":
      return [ArtifactsPage];
    case "attachments":
      return [AttachmentLibrary];
    case "whiteboards":
      return [Whiteboards];
    case "projects":
    case "archived-projects":
      return [Projects];
    case "plans":
    case "archived-plans":
      return [PlanList, LazyPlanWorkspaceShell];
    case "documents":
      return [Documents];
    case "chats":
      return [ChatsView];
    case "agents":
      return [AgentsView];
    case "automations":
      return [AutomationsView];
    case "workflow":
      return [WorkflowPage];
    case "today":
      return [Today];
    case "inbox":
      return [Inbox];
    case "tickets":
      return [];
  }
}

function preloadDestination(view: View, graphOrigin: string | null = null) {
  for (const target of viewsForDestination(view, graphOrigin)) {
    void target.preload({ speculative: true }).catch(() => {});
  }
}

/** Staggers Tier-1 immediate-next views once the first paint is done. */
function usePrefetch() {
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let idle: number | undefined;
    const step = (index: number) => {
      if (cancelled || index >= TIER1_PREFETCH.length) return;
      void TIER1_PREFETCH[index]!.preload({ speculative: true })
        .catch(() => {})
        .finally(() => {
          if (cancelled || index + 1 >= TIER1_PREFETCH.length) return;
          timer = setTimeout(() => step(index + 1), PREFETCH_GAP_MS);
        });
    };
    const start = () => {
      void loadExtendedGlyphs();
      step(0);
    };
    if ("requestIdleCallback" in window) {
      idle = requestIdleCallback(start);
    } else {
      // WebKit has no idle callback.
      timer = setTimeout(start, 500);
    }
    return () => {
      cancelled = true;
      if (idle !== undefined && "cancelIdleCallback" in window)
        cancelIdleCallback(idle);
      if (timer !== undefined) clearTimeout(timer);
    };
  }, []);
}

function MainObjectRuntimeTabsProvider({ children }: { children: ReactNode }) {
  const hasRunningTerminal = useRunningTerminalOwners();
  const extensions = useMemo(
    () => ({ hasRunningTerminal }),
    [hasRunningTerminal],
  );
  return (
    <MainObjectTabsProvider extensions={extensions}>
      {children}
    </MainObjectTabsProvider>
  );
}

export function App() {
  return (
    <WorkspaceReads>
      {/* One tooltip delay for the whole app (DESIGN.md section 4). */}
      <TooltipProvider>
        <RestorePointsProvider>
          <SyncStatusProvider>
            <ChatProvider>
              <MainObjectRuntimeTabsProvider>
                <InboxAttentionProvider>
                  <UpdateShell />
                </InboxAttentionProvider>
              </MainObjectRuntimeTabsProvider>
            </ChatProvider>
            <ExitDialog />
          </SyncStatusProvider>
        </RestorePointsProvider>
      </TooltipProvider>
    </WorkspaceReads>
  );
}

function UpdateShell() {
  const columns = useRead(workspaceStatusColumnsRead, undefined);
  const fields = useRead(workspaceFieldColumnsRead, null);
  const recovery = useDraftRecovery();
  return (
    <UpdatesProvider
      beforeInstall={async () => {
        window.dispatchEvent(new Event("ticketd:window-closing"));
        await recovery.flush();
        window.dispatchEvent(new Event(windowQuittingEvent));
      }}
    >
      <WorkspaceStatusColumns value={columns.value}>
        <WorkspaceFieldColumns value={fields.value}>
          <TicketMoveProvider>
            <AppContent />
          </TicketMoveProvider>
        </WorkspaceFieldColumns>
      </WorkspaceStatusColumns>
    </UpdatesProvider>
  );
}

function ticketsWayBackName(
  key: string | undefined,
  record: string | undefined,
  projects: { id: string; name: string }[],
  plans: { id: string; name: string }[],
  fallback: string,
): string {
  if (record) return record;
  const scope = key ? ticketScopeOf(key) : null;
  if (!scope) return fallback;
  if (scope.kind === "trash") return "Trash";
  if (scope.project === "unlinked") return "No project";
  if (scope.project !== "all")
    return projects.find((p) => p.id === scope.project)?.name ?? fallback;
  if (scope.plan)
    return plans.find((p) => p.id === scope.plan)?.name ?? fallback;
  if (scope.kind === "ready") return "Ready";
  if (scope.kind === "progress") return "In progress";
  return fallback;
}

const attachmentCommands = pageCommands<AttachmentCommands>();
const documentCommands = pageCommands<DocumentCommands>();

/** The palette with the commands of the page on show. */
function PagePalette({
  page,
  ...props
}: Omit<
  ComponentProps<typeof CommandPalette>,
  "attachmentCommands" | "documentCommands"
> & {
  page: View | null;
}) {
  const files = attachmentCommands.use();
  const documents = documentCommands.use();
  return (
    <CommandPalette
      {...props}
      attachmentCommands={page === "attachments" ? files : null}
      documentCommands={page === "documents" ? documents : null}
    />
  );
}

function AppContent() {
  const inboxAttention = useInboxAttention();
  const [todayWork, setTodayWork] = useState<{ reference: string }>();
  const workspaceReplaced = useReplaced();
  const workspaceScope = useWorkspaceScope();
  const [replacingSidebarScope, setReplacingSidebarScope] = useState<symbol>();
  const sidebarLists = useSidebarLists(
    replacingSidebarScope === workspaceScope,
  );
  const [chatWorkspace, setChatWorkspace] = useState(0);
  const pageZoom = usePageZoom();
  useEffect(keepWebviewInStep, []);
  const recoveryGeneration = useDraftRecoveryGeneration();
  const recoveryNotices = useDraftRecoveryNotices();
  const workspaceProblem = useWorkspaceState();
  const createDisabledReason =
    workspaceProblem?.problem === "workspace_read_only"
      ? "The workspace is read-only"
      : editingBlockedReason(workspaceProblem);
  const recovery = useDraftRecovery();
  // Back and Forward arrive on a step; the ticket workspace shows its scope and
  // open ticket as that step left them.
  const arrive = useRef<(place: Place) => void>(undefined);
  const nav = useNavigation({ onArrive: (place) => arrive.current?.(place) });
  const { view, graphOrigin } = nav.place;
  const destinationKey = `${view}:${graphOrigin ?? ""}`;
  const placeSnapshotKey = `${destinationKey}:${nav.place.key ?? ""}:${nav.place.record ?? ""}:${nav.graph.local ?? ""}:${nav.graph.localDependencies ? "1" : "0"}:${nav.graph.workspaceOpen ? "1" : "0"}:${nav.graph.workspaceMounted ? "1" : "0"}:${nav.graph.workspacePlan ?? ""}:${nav.wayBack?.to ?? ""}:${nav.wayBack?.name ?? ""}:${nav.wayBack?.label ?? ""}:${nav.wayBack?.preferReturnCrumb ? "1" : "0"}:${nav.wayBack?.key ?? ""}:${nav.wayBack?.record ?? ""}`;
  const prepared = usePreparedView(
    { place: nav.place, graph: nav.graph, wayBack: nav.wayBack },
    destinationKey,
    (destination) =>
      viewsForDestination(
        destination.place.view,
        destination.place.graphOrigin,
      ),
    placeSnapshotKey,
  );
  const preparedPlace = prepared.place;
  const shownView = preparedPlace.view;
  const shownGraphOrigin = preparedPlace.graphOrigin;
  const shownWayBack = prepared.wayBack;
  const {
    local: shownLocalGraphOrigin,
    localDependencies: shownGraphDependencies,
    workspaceOpen: shownWorkspaceGraphOpen,
    workspaceMounted: shownWorkspaceGraphMounted,
    workspacePlan: shownWorkspaceGraphPlan,
  } = prepared.graph;
  useEffect(() => setReportedRoute(shownView), [shownView]);
  const chat = useChatRequests();
  const mainObjectTabs = useMainObjectTabs();
  // A clicked Chat notification shows the Chats screen; it opens the Chat itself.
  const [seenChatOpen, setSeenChatOpen] = useState(0);
  if (chat.openRequest && chat.openRequest.n !== seenChatOpen) {
    setSeenChatOpen(chat.openRequest.n);
    nav.goTo("chats");
  }
  // A Chat requested from another view brings the person to the Chats screen.
  const [seenChatRequest, setSeenChatRequest] = useState(0);
  if (chat.chatRequest && chat.chatRequest.n !== seenChatRequest) {
    setSeenChatRequest(chat.chatRequest.n);
    nav.goTo("chats");
  }
  const [newChatRequest, setNewChatRequest] = useState(0);
  // Menus and popovers opened in the content panel stay inside it (P3).
  const [contentPanel, setContentPanel] = useState<HTMLElement | null>(null);
  const contentPanelHost = useMemo(
    () => ({ current: contentPanel }),
    [contentPanel],
  );
  const [settingsSection, setSettingsPage] =
    useState<SettingsPageId>("appearance");
  const [pluginFolderRevision, setPluginFolderRevision] = useState(0);
  const [pluginFolderReviewOpen, setPluginFolderReviewOpen] = useState(false);
  const [chatConnectorDialogs, setChatConnectorDialogs] = useState(0);
  const pausePluginFolderRequests = useCallback(() => {
    setChatConnectorDialogs((count) => count + 1);
    return () => setChatConnectorDialogs((count) => count - 1);
  }, []);
  const [syncSetupProvider, setSyncSetupProvider] = useState<SyncProvider>();
  const [sourceControlTarget, setSourceControlTarget] =
    useState<SourceControlTarget>();
  const [instructionProjectId, setInstructionProjectId] = useState<string>();
  const [workflowTab, setWorkflowTab] = useState<WorkflowTab>();
  const [workflowField, setWorkflowField] = useState<string>();
  const [workflowStatusEdit, setWorkflowStatusEdit] =
    useState<StatusFlowIntent>();
  const [workflowStatusVisit, setWorkflowStatusVisit] = useState(0);
  const [workflowDestination, setWorkflowDestination] =
    useState<WorkflowDestination>();
  // A page asked for by an old name opens the page that replaced it.
  const setSettingsSection = useCallback(
    (page: SettingsPageId | LegacySettingsPageId, target?: SettingsTarget) => {
      const nextPage = resolveSettingsPage(page);
      setSettingsPage(nextPage);
      setWorkflowTab(undefined);
      setWorkflowField(undefined);
      setWorkflowStatusEdit(undefined);
      setWorkflowDestination(undefined);
      setSyncSetupProvider(undefined);
      setSourceControlTarget(
        nextPage === "source-control" && target && "githubHost" in target
          ? target
          : undefined,
      );
      setInstructionProjectId(
        nextPage === "instructions" ? target?.projectId : undefined,
      );
    },
    [],
  );
  const [projectSource, setProjectSource] = useState<
    | ({ mode: "setup" } & ProjectSourceSetup)
    | {
        mode: "review";
        projectId: string;
        resumed?: boolean;
        connection?: string;
        closing?: boolean;
      }
    | {
        mode: "edit_remote";
        projectId: string;
        opening: symbol;
        exit?: "close" | "review" | "archived";
      }
    | null
  >(null);
  useThemeSync();
  useInputModality();
  useContextMenuGuard();
  usePrefetch();
  // Settings replaces the sidebar; its way back returns to the view it left.
  // Evidence recovery returns to the same Inbox reading position.
  const [inboxPausedForEvidence, setInboxPausedForEvidence] = useState(false);
  const preserveInbox = shownView === "settings" && inboxPausedForEvidence;
  // Leaving Settings unmounts its navigation, so focus returns to the sidebar
  // entry that opened it.
  const returnToSettingsEntry = useRef(false);
  const settingsEvidenceOrigin = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (shownView !== "settings" && returnToSettingsEntry.current) {
      returnToSettingsEntry.current = false;
      const evidence = settingsEvidenceOrigin.current;
      settingsEvidenceOrigin.current = null;
      // A compact Settings sheet restores focus as it leaves. Let that finish
      // before returning to the original ticket's Evidence and rechecking it.
      const focusSidebar = () =>
        document.getElementById("sidebar-settings")?.focus();
      const frame = evidence
        ? requestAnimationFrame(() => {
            if (
              !evidence.isConnected ||
              evidence.closest('[hidden], [inert], [aria-hidden="true"]')
            ) {
              focusSidebar();
              return;
            }
            evidence.focus();
            window.dispatchEvent(new Event("ticketd:recheck-pull-requests"));
          })
        : null;
      if (frame === null) focusSidebar();
      // The sidebar comes back under a pointer that has not moved: the row it
      // happens to rest on shows no hover fill until the pointer moves, so only
      // the current view reads as selected (LIVE2-12).
      const root = document.documentElement;
      root.dataset.hoverHeld = "";
      const release = () => {
        delete root.dataset.hoverHeld;
        document.removeEventListener("pointermove", release, true);
      };
      document.addEventListener("pointermove", release, true);
      return () => {
        if (frame !== null) cancelAnimationFrame(frame);
        release();
      };
    }
  }, [shownView]);
  const [documentListRequest, setDocumentListRequest] = useState(0);
  const [fullWidthTicketRequest, setFullWidthTicketRequest] = useState(0);
  const [creatingPlan, setCreatingPlan] = useState(false);
  // Settings opens on Set up ticketd until it is finished or hidden.
  const { setupHidden, setupFinished, settingsPage } = usePreferences();
  const setupPending = !setupHidden && !setupFinished;
  // The first page with a problem to fix, kept by the Settings state.
  const needsPageRef = useRef<SettingsSectionId | null>(null);
  // The page last used comes back when nothing needs the person.
  useEffect(() => {
    if (view !== "settings") return;
    const page = navSectionOf(settingsSection);
    if (page && page !== "setup") setPreference("settingsPage", page);
  }, [view, settingsSection]);
  const openView = (next: View, evidence?: HTMLElement) => {
    if (next === "documents" && view === "documents") {
      // Sidebar "Documents" while in Documents returns to the list, not to where
      // a reader came from. From another destination it comes back to the place
      // Documents kept, so a detour does not close the Document.
      nav.clearWayBack();
      setDocumentTarget(null);
      setDocumentListRequest((count) => count + 1);
    }
    // Sidebar "Whiteboards" on an open board returns to the gallery.
    if (next === "whiteboards" && view === "whiteboards") {
      openBoard(null);
      return;
    }
    if (next === "settings" && view !== "settings") {
      settingsEvidenceOrigin.current = evidence ?? null;
      setInboxPausedForEvidence(view === "inbox" && evidence !== undefined);
      setSettingsSection(
        initialSettingsPage({
          setupPending,
          needs: needsPageRef.current,
          last: settingsPage,
        }),
      );
    }
    // Agents in the sidebar is always the directory, as Projects is its list.
    nav.goTo(next, next === "agents" ? { key: "directory" } : {});
  };
  const openAgents = useSteady((route: AgentRoute) => {
    // The sidebar lists the Agents opened here most recently first.
    if ("agentId" in route && route.agentId) rememberOpened(route.agentId);
    nav.openRecord("agents", { key: agentRouteKey(route) });
  });
  const discardUnavailableAgent = useSteady((agentId: string) => {
    nav.replaceUnavailable(
      "agents",
      agentRouteKey({ page: "directory" }),
      (key) => {
        const route = agentRouteOf(key);
        return "agentId" in route && route.agentId === agentId;
      },
    );
  });
  /** The status a Board column asked the workflow page to show open. */
  const [workflowStep, setWorkflowStep] = useState<{
    projectId: string;
    step: string;
  } | null>(null);
  const openWorkflow: NavigateWorkflow = (target, step) => {
    if (typeof target !== "string") {
      openView("settings");
      setSettingsSection("workflow");
      setWorkflowTab(target.tab);
      setWorkflowField(target.field);
      setWorkflowStatusEdit(target.statusEdit);
      setWorkflowDestination(target.destination);
      if (target.statusEdit || target.destination)
        setWorkflowStatusVisit((visit) => visit + 1);
      return;
    }
    const projectId = target;
    setWorkflowStep(step ? { projectId, step } : null);
    nav.openRecord("workflow", { key: projectId });
  };
  function reviewProjectSource(projectId: string, connection?: string) {
    setProjectSource({
      mode: "review",
      projectId,
      ...(connection && { connection }),
    });
  }
  function setupProjectSource(setup: ProjectSourceSetup) {
    setProjectSource({ mode: "setup", ...setup });
    openView("settings");
    setSettingsSection(
      setup.provider === "github" ? "source-github" : "ticket-sources",
    );
  }
  useSyncNavigation({
    openSettings: (provider) => {
      openView("settings");
      setSettingsSection("workspace-sync");
      setSyncSetupProvider(provider);
    },
    // A record that needs review has an Inbox entry that opens its comparison.
    openReview: () => openView("inbox"),
  });
  const [inboxSelection, setInboxSelection] = useState<TriageSelection | null>(
    null,
  );
  const [inboxTarget, setInboxTarget] = useState<{
    reference: string;
    id: string;
    key: number;
  } | null>(null);
  const sidebarFolded = useSidebarFolded();
  const fullChats = shownView === "chats" && shownGraphOrigin === null;
  const [chatSidebarFolded, setChatSidebarFolded] = useState<boolean>();
  // The visit has its own layout and never needs to write the desktop preference.
  if (fullChats !== (chatSidebarFolded !== undefined)) {
    setChatSidebarFolded(fullChats ? true : undefined);
  }
  const toggleChatSidebar = useCallback(() => {
    setChatSidebarFolded((folded) => !folded);
  }, []);
  const sidebarScroll = useRef(0);
  const stopSidebarRestore = useRef<(() => void) | undefined>(undefined);
  // The window opening, and a workspace switch, play the launch cascade; coming
  // back to the window does not.
  const workspaceRoot = useRef<HTMLDivElement>(null);
  const staticShellOnBoot = useRef(hadStaticLaunchFrame());
  const [launches, setLaunches] = useState(0);
  useEffect(() => {
    if (workspaceRoot.current) {
      launch(workspaceRoot.current, {
        staticShell: launches === 0 && staticShellOnBoot.current,
      });
    }
  }, [launches]);
  const [coldStartPending, setColdStartPending] = useState(() =>
    hadStaticLaunchFrame(),
  );
  const [initialRecoveryGen] = useState(() => recoveryGeneration);
  const coldStartTicketSkeleton =
    coldStartPending &&
    shownView === "tickets" &&
    shownGraphOrigin === null &&
    launches === 0 &&
    recoveryGeneration === initialRecoveryGen;
  if (coldStartPending && !coldStartTicketSkeleton) {
    setColdStartPending(false);
  }
  const clearColdStartTicketSkeleton = useCallback(
    () => setColdStartPending(false),
    [],
  );
  const [countsAnswer, setCounts] = useState<{
    scope: symbol;
    value: SidebarCounts;
  }>();
  const counts =
    countsAnswer?.scope === workspaceScope ? countsAnswer.value : null;
  const loadCounts = useRef(() => {});
  useEffect(() => {
    let active = true;
    loadCounts.current = () =>
      void countsClient
        .sidebar()
        .then((value) => {
          if (active)
            setCounts((previous) =>
              keepUnchanged(previous, { scope: workspaceScope, value }),
            );
        })
        .catch(() => {});
    return () => {
      active = false;
    };
  }, [workspaceScope]);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteReference, setPaletteReference] = useState<string | null>(null);
  const [paletteScope, setPaletteScope] = useState<TicketCommandScope | null>(
    null,
  );
  const paletteReturn = useRef<HTMLElement | null>(null);
  const [capture, setCapture] = useState(false);
  // Capture has no trigger of its own, so closing it returns focus to whatever opened it.
  const captureReturn = useRef<HTMLElement | null>(null);
  const openCapture = (from?: HTMLElement | null) => {
    captureReturn.current =
      from ??
      (document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null);
    setCapture(true);
  };
  const closeCapture = () => {
    setCapture(false);
    const target = captureReturn.current;
    captureReturn.current = null;
    const active = document.activeElement;
    if (
      (!active || active === document.body) &&
      target?.isConnected &&
      !target.closest("[hidden], [inert]")
    )
      target.focus({ preventScroll: true });
  };
  // Capture is reachable from anywhere: Mod+Shift+N opens it without leaving the current view.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        (event.metaKey || event.ctrlKey) &&
        event.shiftKey &&
        !event.altKey &&
        event.key.toLowerCase() === "n"
      ) {
        event.preventDefault();
        openCapture();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  const documentTargetKey = useRef(0);
  // The Artifact a link asked for, with the place inside it that the link names.
  const artifactTargetKey = useRef(0);
  const [artifactTarget, setArtifactTarget] = useState<ArtifactTarget | null>(
    null,
  );
  const [documentTarget, setDocumentTarget] = useState<{
    id: string | null;
    key: number;
    recall?: boolean;
  } | null>(null);
  // The open board is the page's record; it stays while another page shows.
  const [shownBoard, setShownBoard] = useState<string | null>(null);
  if (shownView === "whiteboards" && shownBoard !== preparedPlace.record)
    setShownBoard(preparedPlace.record);
  const openBoard = (board: string | null) =>
    nav.openRecord("whiteboards", { record: board });
  const noteLink = useNoteLink(
    openBoard,
    shownView === "whiteboards" && shownBoard !== TRASH ? shownBoard : null,
  );
  const [creating, setCreating] = useState(false);
  // The status a group's Add action asked for; the sidebar's New ticket has none.
  const [createType, setCreateType] = useState<string | null>();
  const [createStatus, setCreateStatus] = useState<string | undefined>();
  const createTriggerRef = useRef<HTMLElement | null>(null);
  // Create ticket from selection: the passage the dialog starts with.
  const [createSeed, setCreateSeed] = useState<
    (NewTicketSeed & { key: number; project: string | null }) | null
  >(null);
  const seedCount = useRef(0);
  const newTicketBlocked = editingBlockedReason(workspaceProblem);
  useEffect(() => {
    setNewTicketHandler((seed) => {
      if (newTicketBlocked) return;
      void (async () => {
        let project = seed.project ?? null;
        if (!project && seed.reference)
          project = await client
            .showTicket(seed.reference)
            .then((ticket) => ticket.project_id ?? null)
            .catch(() => null);
        createTriggerRef.current = null;
        setCreateStatus(undefined);
        seedCount.current += 1;
        setCreateSeed({ ...seed, key: seedCount.current, project });
        setCreating(true);
      })();
    }, newTicketBlocked);
    return () => setNewTicketHandler(null);
  }, [newTicketBlocked]);
  // C opens New ticket over the current view, unless typing or another
  // dialog or menu has the keys (P18).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat) return;
      if (!matchesShortcut(event, "new-ticket")) return;
      const target = event.target;
      if (
        target instanceof Element &&
        target.closest(
          "input, textarea, select, [contenteditable], [role=dialog], [role=alertdialog], [role=menu], [role=listbox]",
        )
      )
        return;
      event.preventDefault();
      if (editingBlockedReason(workspaceProblem)) return;
      const focused = document.activeElement;
      createTriggerRef.current =
        focused instanceof HTMLButtonElement ? focused : null;
      setCreateStatus(undefined);
      setCreating(true);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [workspaceProblem]);
  const workspace = useTicketWorkspace(nav.goTo, setCreating, {
    places: nav.places,
    queueCounts: counts,
    active: shownView === "tickets",
    // Opening beside the Inbox Chat is a history step tied to that Chat;
    // triage list selection itself keeps Inbox as the place.
    onOpen: (record, key) => {
      if (shownView === "tickets") nav.openRecord("tickets", { key, record });
      else if (shownView === "inbox" && inboxSelection?.kind === "chat")
        nav.openRecord("inbox", {
          key: inboxSelection.chat.id,
          record,
        });
    },
    onWalk: (record) => {
      if (shownView === "tickets") nav.walk(record);
    },
  });
  const {
    projects,
    plans,
    setSelected,
    openExternal,
    clearOpened,
    error,
    loading,
    revision,
    refresh,
    sourceHealth,
    connectionRefreshes,
    verifiedCredentials,
    sourceHealthReadFailure,
    readSourceHealth,
    sourceEntries,
    githubIntegration,
    sourceCatalogFailure,
    githubCatalogFailure,
    githubReadinessFailure,
    sourceCatalogLoading,
    checkSourceCatalogForPage,
    checkedSourceCatalogPage,
    readSourceEntries,
    refreshGithubReadiness,
    checkGithubReadiness,
    sourceConnectionsChanged,
    sourceRefresh,
    refreshSources,
    create,
    scope,
    navigation,
  } = workspace;
  const ticketsKey = ticketScopeKey(navigation);
  // The sidebar lists the Projects and Plans opened here most recently first.
  useEffect(() => {
    if (view !== "tickets") return;
    for (const id of [navigation.project, navigation.plan])
      if (id && id !== "all" && id !== "unlinked") rememberOpened(id);
  }, [view, navigation.project, navigation.plan]);
  // The place on screen, for the way back a jump or link leaves.
  const placeName =
    shownView === "tickets" ? workspace.scopeName : destinationName(shownView);
  const discardUnavailableTicketScope = useSteady(() => {
    if (
      nav.replaceUnavailable("tickets", ALL_TICKETS, workspace.scopeUnavailable)
    )
      workspace.leaveUnavailableScope();
  });
  useEffect(() => {
    arrive.current = (place) => {
      if (place.view === "tickets") {
        if (workspace.scopeUnavailable(place.key))
          discardUnavailableTicketScope();
        else workspace.restore(place.key, place.record);
      } else if (place.view === "documents") {
        // A Documents step with no record returns to the list; one with a
        // record opens it unless the reader already shows it.
        if (!place.record)
          setDocumentTarget({ id: null, key: ++documentTargetKey.current });
        else if (
          nav.places.recall("documents", DOCUMENTS_PLACE_KEY)?.open !==
          place.record
        )
          setDocumentTarget({
            id: place.record,
            key: ++documentTargetKey.current,
            recall: true,
          });
      }
    };
  });
  const { walk, back, forward } = nav;
  const closeInboxBeside = useCallback(() => walk(null), [walk]);
  useHistoryKeys(() => {
    if (shownView === "settings") returnToSettingsEntry.current = true;
    back();
  }, forward);
  // Workspace info excludes Trash. Join the existing Trash read before
  // treating an empty filtered list as a brand-new Workspace.
  const [workspaceInfo, setWorkspaceInfo] = useState<WorkspaceInfo | null>(
    null,
  );
  // Whether the info has been read yet, whatever it said: until then nobody
  // knows if this Workspace is new.
  const [infoRead, setInfoRead] = useState(false);
  const nonEmptyInfoGen = useRef<number | null>(null);
  const hasTicketsCount = (counts?.total ?? 0) > 0;
  useEffect(() => {
    if (nonEmptyInfoGen.current === recoveryGeneration && hasTicketsCount) {
      return;
    }
    let live = true;
    void workspaceClient
      .info()
      .then(async (info) => {
        if (info.tickets === 0 && (await client.listTrash()).length > 0)
          return null;
        return info;
      })
      .then(
        (info) => {
          if (!live) return;
          nonEmptyInfoGen.current =
            info !== null && info.tickets > 0 ? recoveryGeneration : null;
          setWorkspaceInfo((previous) => keepUnchanged(previous, info));
          setInfoRead(true);
        },
        () => {
          if (!live) return;
          nonEmptyInfoGen.current = null;
          setWorkspaceInfo(null);
          setInfoRead(true);
        },
      );
    return () => {
      live = false;
    };
  }, [revision, hasTicketsCount, recoveryGeneration]);
  // Nothing but tickets could be missing: no other content, no failed read, no
  // filter that would hide one.
  const nothingElse =
    workspace.listKnown &&
    workspace.projectsKnown &&
    workspace.plansKnown &&
    !workspace.queryError &&
    !workspace.projectsFailure &&
    !workspace.plansFailure &&
    workspaceInfo?.documents === 0 &&
    workspaceInfo.projects === 0 &&
    workspaceInfo.active_plans === 0 &&
    projects.length === 0 &&
    plans.length === 0 &&
    !error &&
    navigation.kind === "all" &&
    navigation.project === "all" &&
    !navigation.plan &&
    !workspace.query &&
    !workspace.status &&
    !workspace.tags.length &&
    !workspace.tagGroups.length &&
    !workspace.typeFilterActive &&
    !workspace.availability &&
    workspace.source === "all";
  const noTickets =
    workspaceInfo?.tickets === 0 &&
    !loading &&
    workspace.tickets.length === 0 &&
    workspace.opened.length === 0 &&
    (counts?.total ?? 0) === 0 &&
    (workspace.counts?.total ?? 0) === 0;
  // The first ticket reaches the info and the counts, and opens, before the
  // list has read it. So once it was created from the guide, the guide stays
  // until the list holds a ticket, and the list never shows "No tickets yet" in
  // between. A failed read gives up the wait.
  const [firstCreated, setFirstCreated] = useState(false);
  if (firstCreated && workspace.tickets.length > 0) setFirstCreated(false);
  const firstRun =
    nothingElse &&
    (noTickets ||
      (firstCreated &&
        workspace.tickets.length === 0 &&
        !workspace.refreshFailed));
  // Writes made outside a ticket's page (the palette, bulk edits) report to the
  // Ticket reads, so the loaded List and an open ticket show them at once.
  const reportChange = useTicketChanged();
  const createTicket = async (...args: Parameters<typeof create>) => {
    if (!args[6]) setCreateType(undefined);
    if (firstRun) setFirstCreated(true);
    try {
      const reference = await create(...args);
      if (createSeed?.todayRow) {
        await todayClient.convert(
          createSeed.todayRow,
          reference,
          `today:${args[7] ?? reference}`,
        );
        await reportChange();
        setCreateSeed(null);
      }
      return reference;
    } catch (reason) {
      setFirstCreated(false);
      throw reason;
    }
  };
  // The guide is a page of its own: when the list holds the first ticket the
  // guide goes and the list arrives in its place, which `ViewRegion` plays as a
  // switch.
  const ticketsShown =
    (shownView === "tickets" || shownView === "inbox") &&
    shownGraphOrigin === null;
  const guideShown =
    firstRun && shownView === "tickets" && shownGraphOrigin === null;
  // Before the guide or the list can be chosen, the list shows neither its
  // placeholders nor "No tickets yet": in a new Workspace the guide is the first
  // thing seen. A Workspace the info says has tickets, documents, projects or
  // Plans is known not to be new, so its list shows at once; a failed read gives
  // up the wait.
  const looksNew =
    workspaceInfo?.tickets === 0 &&
    workspaceInfo.documents === 0 &&
    workspaceInfo.projects === 0 &&
    workspaceInfo.active_plans === 0;
  const [hintDay, setHintDay] = useState<string | null>(null);
  const { startToday } = nav;
  const settledLaunch = useRef(false);
  useEffect(() => {
    if (!infoRead || settledLaunch.current) return;
    if (looksNew) {
      settledLaunch.current = true;
      return;
    }
    let current = true;
    void planningClient.migrationHint().then(
      (settings) => {
        if (!current) return;
        settledLaunch.current = true;
        setHintDay(settings.migration_hint_day ?? null);
        if (settings.start_on_today !== false) startToday();
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [infoRead, looksNew, startToday]);
  const firstRunScope =
    projects.length === 0 &&
    plans.length === 0 &&
    navigation.kind === "all" &&
    navigation.project === "all" &&
    !navigation.plan &&
    !workspace.query &&
    !workspace.status &&
    !workspace.tags.length &&
    !workspace.tagGroups.length &&
    !workspace.typeFilterActive &&
    !workspace.availability &&
    workspace.source === "all";
  const firstRunPending =
    shownView === "tickets" &&
    shownGraphOrigin === null &&
    !firstRun &&
    firstRunScope &&
    workspace.tickets.length === 0 &&
    !workspace.queryError &&
    !workspace.projectsFailure &&
    !workspace.plansFailure &&
    (!infoRead ||
      (looksNew &&
        !(
          workspace.listKnown &&
          workspace.projectsKnown &&
          workspace.plansKnown
        )));
  const hideForFirstRunPending = firstRunPending && !coldStartTicketSkeleton;
  const goTo = (target: GoTo) => {
    if (
      target === "all" ||
      target === "ready" ||
      target === "progress" ||
      target === "trash"
    ) {
      scope(target);
      nav.goTo("tickets");
    } else openView(target);
  };
  function showTodayWork(reference: string) {
    setTodayWork({ reference });
    openView("today");
  }
  function actionReference() {
    const focused =
      document.activeElement instanceof Element
        ? document.activeElement.closest<HTMLElement>(
            "[data-ticket-reference], [data-board-reference], [data-overview-reference]",
          )
        : null;
    return (
      focused?.dataset.ticketReference ??
      focused?.dataset.boardReference ??
      focused?.dataset.overviewReference ??
      (shownView === "tickets" ? workspace.selected : null)
    );
  }
  function openPalette(
    scope: TicketCommandScope | null = null,
    origin?: HTMLElement,
  ) {
    paletteReturn.current =
      origin ??
      (document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null);
    setPaletteReference(actionReference());
    setPaletteScope(scope);
    setPaletteOpen(true);
  }
  function openTicketUpdate() {
    if (workspace.selected) requestTicketUpdate(workspace.selected);
  }
  function addTicketToToday(reference: string) {
    void todayClient
      .list()
      .then(
        (list) => {
          if (
            workingRows(list, inboxAttention, [], Date.now()).some(
              ({ tickets }) => tickets.has(reference),
            )
          ) {
            showTodayWork(reference);
            return;
          }
          return todayClient.write({
            operation: "add",
            target: { type: "record", kind: "ticket", id: reference },
          });
        },
        () =>
          todayClient.write({
            operation: "add",
            target: { type: "record", kind: "ticket", id: reference },
          }),
      )
      .then(
        () => reportChange(),
        (reason: unknown) => {
          const failure = describeFailure(reason, "add the ticket to Today");
          workspace.setError(`${failure.title}. ${failure.sentence}`);
        },
      );
  }
  useCommandKeys(
    () => openPalette(),
    goTo,
    (event) => {
      const reference = actionReference();
      if (!reference) return false;
      if (matchesShortcut(event, "ticket-add-today") && !createDisabledReason) {
        addTicketToToday(reference);
        return true;
      }
      const action = ticketCommandActions.find((action) =>
        matchesShortcut(event, action.shortcut),
      );
      if (action) {
        openPalette(action.scope);
        return true;
      }
      if (
        matchesShortcut(event, "ticket-assign") &&
        editingBlockedReason(workspaceProblem) === null
      ) {
        // On a card or a row the picker opens there; on a ticket, in Properties.
        const row = document.activeElement?.closest<HTMLElement>(
          "[data-ticket-reference], [data-board-reference], [data-overview-reference]",
        );
        const anchor = row ?? ticketProperties(reference);
        if (!anchor) return false;
        openAgentPicker(reference, anchor);
        return true;
      }
      if (matchesShortcut(event, "ticket-copy-reference")) {
        void navigator.clipboard.writeText(reference);
        return true;
      }
      if (
        matchesShortcut(event, "ticket-update") &&
        editingBlockedReason(workspaceProblem) === null &&
        shownView === "tickets" &&
        workspace.selected === reference
      ) {
        requestTicketUpdate(reference, undefined, true);
        return true;
      }
      return false;
    },
  );
  useNativeTabsShortcut("command-palette", () => openPalette());
  useEffect(() => loadCounts.current(), [revision, workspaceScope]);
  const openGraphItem = (node: GraphData["nodes"][number]) =>
    nav.keepGraph(() => openGraphTarget(node));
  const openGraphTarget = (node: GraphData["nodes"][number]) => {
    nav.showGraph(null);
    if (node.kind === "document") {
      setDocumentTarget({ id: node.id, key: ++documentTargetKey.current });
      nav.openRecord("documents", { record: node.id });
    } else if (node.kind === "plan") {
      scope("all", "all", node.id);
      nav.goTo("tickets");
    } else if (node.ticket_reference) {
      openExternal(node.ticket_reference);
      nav.openRecord("tickets", {
        key: ticketsKey,
        record: node.ticket_reference,
      });
    }
  };
  const pendingSourceSetup =
    projectSource?.mode === "setup" ? projectSource : null;
  const scopedProject = projects.find((item) => item.id === navigation.project);
  useQuickCaptureBridge({
    activeProjectId:
      scopedProject && !scopedProject.archived ? scopedProject.id : null,
    onOpenTicket: (ref) => {
      void reportChange();
      openExternal(ref);
      nav.openRecord("tickets", { key: ticketsKey, record: ref });
    },
    onOpenDocument: (id) => {
      void reportChange();
      setDocumentTarget({ id, key: ++documentTargetKey.current });
      nav.openRecord("documents", { record: id });
    },
    onOpenNote: (id) => {
      void reportChange();
      noteLink.show(id);
      openBoard(SCRATCHPAD_BOARD_ID);
    },
    onOpenChats: () => {
      openView("chats");
    },
    onOpenInbox: () => {
      openView("inbox");
    },
    onOpenSettings: (section) => {
      openView("settings");
      setSettingsSection(resolveSettingsPage(section));
    },
  });
  const sourceProject = projects.find(
    (item) => item.id === projectSource?.projectId,
  );
  if (sourceProject?.archived && projectSource) {
    if (projectSource.mode === "review" && !projectSource.closing)
      setProjectSource({ ...projectSource, closing: true });
    if (
      projectSource.mode === "edit_remote" &&
      projectSource.exit !== "archived"
    )
      setProjectSource({ ...projectSource, exit: "archived" });
    if (projectSource.mode === "setup") setProjectSource(null);
  }
  // The sidebar is drawn again only when it shows something else.
  const openPaletteFrom = useSteady((origin: HTMLElement) =>
    openPalette(null, origin),
  );
  const openFromSidebar = useSteady((next: View) => openView(next));
  // A sidebar view always shows its list, not an open graph: the move to it
  // closes the graph.
  const scopeFromSidebar = useSteady((...args: Parameters<typeof scope>) => {
    scope(...args);
  });
  const projectRead = useMemo(
    () => ({
      known: workspace.projectsKnown,
      failure: workspace.projectsFailure,
      retry: workspace.retryProjects,
    }),
    [
      workspace.projectsKnown,
      workspace.projectsFailure,
      workspace.retryProjects,
    ],
  );
  const planRead = useMemo(
    () => ({
      known: workspace.plansKnown,
      failure: workspace.plansFailure,
      retry: workspace.refreshPlans,
    }),
    [workspace.plansKnown, workspace.plansFailure, workspace.refreshPlans],
  );
  const selectedScopeMissing =
    view === "tickets" &&
    !shownWorkspaceGraphOpen &&
    workspace.scopeUnavailable(nav.place.key);
  useEffect(() => {
    if (selectedScopeMissing) discardUnavailableTicketScope();
  }, [selectedScopeMissing, discardUnavailableTicketScope]);
  const createFromSidebar = useCallback((value: boolean) => {
    if (value) setCreateStatus(undefined);
    setCreating(value);
  }, []);
  const sidebarAgentRoute = useMemo(
    () => (view === "agents" ? agentRouteOf(nav.place.key) : null),
    [view, nav.place.key],
  );
  const openSourceSettings = useSteady((connection?: string) => {
    openView("settings");
    setSettingsSection(
      connection
        ? resolveSettingsPage(sourceSettingsPageId(connection))
        : "ticket-sources",
    );
  });
  const refreshAllSources = useSteady(() => refreshSources());
  // Ticket pages read this, the hidden ones too: it changes only with its parts.
  const sourceActivity = useMemo<SourceActivity>(
    () => ({
      refreshing:
        sourceHealth.refreshing ||
        sourceRefresh.running ||
        Object.keys(connectionRefreshes.running).length > 0 ||
        connectionRefreshes.active.size > 0,
      sources: sourceHealth.sources,
      pausedProgramConnections: sourceHealth.paused_program_connections,
      connectionRefreshes,
      entries: sourceEntries,
      github: githubIntegration,
      catalogFailure: sourceCatalogFailure,
      githubFailure: githubCatalogFailure,
      githubReadinessFailure,
      catalogLoading: sourceCatalogLoading,
      checkCatalogForPage: checkSourceCatalogForPage,
      checkedCatalogPage: checkedSourceCatalogPage,
      readCatalog: readSourceEntries,
      refreshGithubReadiness,
      checkGithubReadiness,
      intervalSecs: sourceHealth.interval_secs ?? null,
      openSettings: openSourceSettings,
      refreshAll: refreshAllSources,
      verifiedCredentials,
      healthReadFailure: sourceHealthReadFailure,
      readHealth: readSourceHealth,
    }),
    [
      sourceHealth,
      sourceRefresh.running,
      connectionRefreshes,
      sourceEntries,
      githubIntegration,
      sourceCatalogFailure,
      githubCatalogFailure,
      githubReadinessFailure,
      sourceCatalogLoading,
      checkSourceCatalogForPage,
      checkedSourceCatalogPage,
      readSourceEntries,
      refreshGithubReadiness,
      checkGithubReadiness,
      openSourceSettings,
      refreshAllSources,
      verifiedCredentials,
      sourceHealthReadFailure,
      readSourceHealth,
    ],
  );
  const sourceRevision = useMemo(
    () =>
      JSON.stringify(
        sourceEntries.map(({ saved, integration_revision }) => [
          saved?.id,
          saved?.saved_at,
          integration_revision,
        ]),
      ),
    [sourceEntries],
  );
  function finishProjectSourceSetup(connection: string) {
    if (!pendingSourceSetup) return;
    void reportChange();
    nav.back();
    setProjectSource({
      mode: "review",
      projectId: pendingSourceSetup.projectId,
      resumed: true,
      connection,
    });
  }
  const bulk = useBulkEdit(reportChange);
  const discardChatWorkspace = () => {
    chat.replaceWorkspace?.();
    setSeenChatOpen(0);
    setSeenChatRequest(0);
    setChatWorkspace((generation) => generation + 1);
    setNewChatRequest(0);
  };
  // A restore or a download from Drive replaced the whole Workspace: the
  // selection, the opened pages and a failed bulk change describe the old one.
  // The report reloads the list through the shared version.
  const replaceWorkspace = async () => {
    setReplacingSidebarScope(workspaceScope);
    setInboxPausedForEvidence(false);
    settingsEvidenceOrigin.current = null;
    setProjectSource(null);
    setSelected(null);
    setDocumentTarget({ id: null, key: ++documentTargetKey.current });
    clearOpened();
    bulk.reset();
    mainObjectTabs.registry.reset();
    stopSidebarRestore.current?.();
    stopSidebarRestore.current = undefined;
    sidebarScroll.current = 0;
    nav.reset();
    await workspaceReplaced();
    // After the reads are dropped, so the launch does not animate the old
    // Workspace's rows; the new ones arrive as their list loads. The list's own
    // read is not one of those, so rows it already began to animate are skipped
    // by the launch (arrive.ts).
    setLaunches((count) => count + 1);
  };
  const openNotifiedTicket = (reference: string) => {
    setInboxTarget(null);
    openExternal(reference);
    nav.openRecord("tickets", { key: ticketsKey, record: reference });
  };
  useReminderNotifications(openNotifiedTicket);
  const isMobile = useIsMobile();
  const restoreSidebarScroll = useCallback(
    (body: HTMLDivElement | null) => {
      stopSidebarRestore.current?.();
      stopSidebarRestore.current = undefined;
      if (body && !isMobile && !fullChats) {
        stopSidebarRestore.current = restoreSidebarOffset(
          body,
          sidebarScroll.current,
          (top) => {
            stopSidebarRestore.current = undefined;
            sidebarScroll.current = top;
          },
        );
      }
    },
    [fullChats, isMobile],
  );
  const rememberSidebarScroll = useCallback(
    (position: number) => {
      if (!isMobile && !fullChats && !stopSidebarRestore.current)
        sidebarScroll.current = position;
    },
    [fullChats, isMobile],
  );
  const { resolvePaletteFocus, resolveSettingsFocus, resolveNavigationFocus } =
    useResponsiveNavigationFocus(isMobile, paletteReturn, shownView);
  /**
   * The run a ticket, the Inbox or a notification asked to see, opened by the
   * Automations page.
   */
  const [runTarget, setRunTarget] = useState<{
    id: string;
    key: number;
  } | null>(null);
  const openRun = (id: string) => {
    setRunTarget({ id, key: Date.now() });
    nav.goTo("automations");
  };
  useAutomationNotifications(openNotifiedTicket, openRun);
  /** The Automation a status asked to see, opened by the Automations page. */
  const [automationTarget, setAutomationTarget] = useState<{
    id: string;
    key: number;
  } | null>(null);
  const openAutomation = (id: string) => {
    setAutomationTarget({ id, key: Date.now() });
    nav.goTo("automations");
  };
  const hasWorkspaceBand = Boolean(workspaceProblem || recoveryNotices);
  const bandNavigationKey = `${shownView}\0${workspace.selected ?? ""}\0${settingsSection}\0${shownGraphOrigin ?? ""}\0${ticketsKey}`;
  const bandReserved = useBandContinuity(
    hasWorkspaceBand,
    contentPanel,
    bandNavigationKey,
  );
  const workspaceRetry = useRef<Promise<void> | null>(null);
  const retryWorkspace = () => {
    if (workspaceRetry.current) return workspaceRetry.current;
    const failed = getWorkspaceFailure();
    const attempt = (async () => {
      await recovery.flush();
      // sidebar_counts delivers due reminders in a write transaction: reads alone cannot prove recovery.
      setCounts({ scope: workspaceScope, value: await countsClient.sidebar() });
      clearWorkspaceFailure(failed);
      await refresh({ reportFailure: true });
    })();
    workspaceRetry.current = attempt;
    void attempt
      .finally(() => {
        if (workspaceRetry.current === attempt) workspaceRetry.current = null;
      })
      .catch(() => {});
    return attempt;
  };
  const steadyRetryWorkspace = useSteady(retryWorkspace);
  const workspaceBand = useMemo(
    () =>
      workspaceProblem ? (
        <WorkspaceBand onRetry={steadyRetryWorkspace} />
      ) : (
        recoveryNotices
      ),
    [workspaceProblem, steadyRetryWorkspace, recoveryNotices],
  );
  const deferredWorkspaceLabel =
    !bandReserved && hasWorkspaceBand
      ? workspaceProblem
        ? workspaceMessages[workspaceProblem.problem]
        : "Legacy drafts need review. Files stay protected."
      : null;
  const steadyOpenNarrowPalette = useSteady((origin?: HTMLElement) =>
    openPalette(null, origin),
  );
  const steadyReturnToGraph = useSteady(() =>
    nav.showGraph(shownLocalGraphOrigin ?? WORKSPACE_GRAPH),
  );
  const steadyReturnBack = useSteady(() => nav.back());
  const shellNotice = useMemo(
    () =>
      deferredWorkspaceLabel ? (
        <WorkspaceNotice label={deferredWorkspaceLabel}>
          {workspaceBand}
        </WorkspaceNotice>
      ) : null,
    [deferredWorkspaceLabel, workspaceBand],
  );
  const narrowWaitingRuns = counts?.runs_needing_you ?? 0;
  const narrowUnreadInbox = counts?.unread_inbox ?? 0;
  const shellNav = useMemo(
    () =>
      isMobile && shownView !== "settings" ? (
        <NarrowNav
          onOpenPalette={steadyOpenNarrowPalette}
          waitingRuns={narrowWaitingRuns}
          unreadInbox={narrowUnreadInbox}
        />
      ) : (
        false
      ),
    [
      isMobile,
      shownView,
      steadyOpenNarrowPalette,
      narrowWaitingRuns,
      narrowUnreadInbox,
    ],
  );
  const wayBackName = shownWayBack?.name;
  const hasWayBack = Boolean(shownWayBack);
  const shellCrumb = useMemo(
    () =>
      (shownWorkspaceGraphOpen || shownLocalGraphOrigin) &&
      shownGraphOrigin === null ? (
        <ReturnCrumb
          origin={shownLocalGraphOrigin ? "Graph" : "Workspace graph"}
          label={
            shownLocalGraphOrigin ? "Back to graph" : "Back to workspace graph"
          }
          onReturn={steadyReturnToGraph}
        />
      ) : shownView === "tickets" && hasWayBack && wayBackName !== undefined ? (
        // A jump or link replaced a place: the
        // list header names it, and does what Back does.
        <ReturnCrumb
          origin={wayBackName}
          separator={false}
          onReturn={steadyReturnBack}
        />
      ) : (
        false
      ),
    [
      shownWorkspaceGraphOpen,
      shownLocalGraphOrigin,
      shownGraphOrigin,
      steadyReturnToGraph,
      shownView,
      hasWayBack,
      wayBackName,
      steadyReturnBack,
    ],
  );
  const showWorkspaceNotice = () => {
    const triggers = [
      ...document.querySelectorAll<HTMLButtonElement>(
        "[data-workspace-notice]",
      ),
    ];
    (
      triggers.find((trigger) => trigger.getClientRects().length > 0) ??
      triggers.find((trigger) => !trigger.closest("[hidden]"))
    )?.click();
  };
  // The Ticket the Inbox selection is about, for the Inbox commands, and the
  // one the palette is acting on. Both share the open Ticket's read.
  const inboxReference =
    shownView === "inbox" && inboxSelection?.kind === "entry"
      ? inboxSelection.entry.reference
      : null;
  // Undefined until read, null once the Ticket is gone.
  const inboxRecord = useTicketRecord(inboxReference ?? null).value;
  const inboxTicket = inboxRecord ?? undefined;
  // Read only while the palette is open: a closed one has no use for it.
  const paletteTicket =
    useTicketRecord(paletteOpen ? paletteReference : null).value ?? undefined;
  // Hidden views mount on their first visit, then stay to keep their state.
  // Delay mounting until the destination's lazy view chunk is ready so the
  // pane never shows an empty suspense fallback.
  const paletteMounted = useVisited(paletteOpen);
  const createTicketMounted = useVisited(creating || Boolean(createSeed));
  const createPlanMounted = useVisited(creatingPlan);
  const projectsShown =
    shownView === "projects" || shownView === "archived-projects";
  const projectsMounted = useVisited(projectsShown);
  const documentsMounted = useVisited(shownView === "documents" || capture);
  const chatsMounted = useVisited(shownView === "chats");
  const filesShown = shownView === "attachments" && shownGraphOrigin === null;
  const filesMounted = useVisited(filesShown);
  const whiteboardsShown =
    shownView === "whiteboards" && shownGraphOrigin === null;
  const whiteboardsMounted = useVisited(whiteboardsShown);
  // Whether, not which: moving between Chats must not draw the whole app again.
  const [chatOpen, setChatOpen] = useState(false);
  const noteOpenChat = useCallback(
    (id: string | null) => setChatOpen(id !== null),
    [],
  );
  // Main objects (Chat, Ticket, Plan) keep an open Tabs panel as you move among
  // them; navigating from a main object to an ordinary list, empty Chats list /
  // New Chat draft, Documents library, or Settings closes the panel cleanly
  // without clearing saved per-object tabs.
  const activeMainObjectKind =
    shownGraphOrigin !== null
      ? null
      : shownView === "chats"
        ? chatOpen
          ? "chat"
          : null
        : shownView === "tickets"
          ? workspace.selected
            ? "ticket"
            : !workspace.trash && navigation.plan
              ? "plan"
              : null
          : shownView === "inbox"
            ? workspace.selected
              ? "ticket"
              : inboxSelection?.kind === "chat"
                ? "chat"
                : null
            : null;
  const previousMainObjectKind = useRef<string | null>(activeMainObjectKind);
  useEffect(() => {
    const previous = previousMainObjectKind.current;
    previousMainObjectKind.current = activeMainObjectKind;
    if (previous !== null && activeMainObjectKind === null) {
      mainObjectTabs.registry.setPanelOpen(false);
    }
  }, [activeMainObjectKind, mainObjectTabs.registry]);
  const promoteRecord = useSteady((target: RecordTabTarget) => {
    if (target.recordKind === "ticket") {
      openExternal(target.reference);
      if (
        shownView === "chats" ||
        (shownView === "tickets" && Boolean(navigation.plan))
      ) {
        setFullWidthTicketRequest((count) => count + 1);
      }
      nav.openRecord("tickets", {
        key: ticketsKey,
        record: target.reference,
        from:
          shownView === "tickets" && workspace.selected
            ? workspace.selected
            : placeName,
        promote: true,
      });
      return;
    }
    const planKey = ticketScopeKey({
      kind: "all",
      project: "all",
      plan: target.id,
    });
    scope("all", "all", target.id);
    nav.openRecord("tickets", {
      key: planKey,
      record: null,
      from:
        shownView === "tickets" && workspace.selected
          ? workspace.selected
          : placeName,
      promote: true,
    });
  });
  const recordTabExtensions = useMemo(() => {
    const recordExtension = createRecordTabExtension({
      projects,
      plans,
      onPromoteRecord: promoteRecord,
    });
    return {
      ...mainObjectTabs.extensions,
      ...recordExtension,
      stageRenderers: {
        ...mainObjectTabs.extensions.stageRenderers,
        ...recordExtension.stageRenderers,
        chat: renderChatTab,
      },
    };
  }, [mainObjectTabs.extensions, projects, plans, promoteRecord]);
  return (
    <MainObjectTabsProvider
      registry={mainObjectTabs.registry}
      extensions={recordTabExtensions}
    >
      <PageNavigation
        run={openRun}
        automation={openAutomation}
        workflow={openWorkflow}
      >
        <SaveAsArtifactProvider
          onSaved={(saved, overtaken) => {
            nav.places.remember("artifacts", ARTIFACTS_PLACE_KEY, {
              ...freshArtifactsPlace,
              open: { id: saved.id, version: overtaken?.baseId ?? null },
              expanded: Boolean(overtaken),
              draft: overtaken?.draftId,
            });
            openView("artifacts");
          }}
        >
          <ShellNavigation
            views={(view) =>
              view === "agents"
                ? openAgents({ page: "directory" })
                : openView(view)
            }
            pausePluginFolderRequests={pausePluginFolderRequests}
            showTodayWork={showTodayWork}
            setup={{
              newTicket: (trigger) => {
                createTriggerRef.current = trigger;
                setCreateStatus(undefined);
                setCreating(true);
              },
              startChat: () => {
                setNewChatRequest((count) => count + 1);
                openView("chats");
              },
              newTicketDisabledReason: createDisabledReason,
            }}
            graph={(id, options) => {
              const isWorkspaceGraph =
                id === WORKSPACE_GRAPH || !!options?.workspacePlan;
              if (isWorkspaceGraph && !workspaceGraphEnabled) return;
              // A ticket's graph opened from its header or rail starts on its
              // dependencies; anything else shows all connections.
              nav.openGraph(isWorkspaceGraph ? WORKSPACE_GRAPH : id, {
                dependencies: options?.dependencies ?? false,
                workspacePlan: options?.workspacePlan ?? null,
              });
            }}
            settings={(page, target) => {
              const evidence =
                shownView !== "settings" && page === "source-control" && target
                  ? [
                      ...document.querySelectorAll<HTMLElement>(
                        "#ticket-evidence-heading",
                      ),
                    ].find(
                      (heading) =>
                        !heading.closest(
                          '[hidden], [inert], [aria-hidden="true"]',
                        ),
                    )
                  : undefined;
              openView("settings", evidence);
              setSettingsSection(page, target);
            }}
          >
            <SteadyProvider
              context={TicketNavigation}
              value={(reference, options) => {
                if (options?.promote) {
                  promoteRecord({
                    recordKind: "ticket",
                    reference,
                    ...(options.title && { title: options.title }),
                  });
                  return;
                }
                openExternal(reference);
                if (shownView === "chats")
                  setFullWidthTicketRequest((count) => count + 1);
                nav.openRecord("tickets", {
                  key: ticketsKey,
                  record: reference,
                  from: placeName,
                });
              }}
            >
              <ArtifactLinks
                onOpen={(destination) => {
                  setArtifactTarget({
                    ...destination,
                    key: ++artifactTargetKey.current,
                  });
                  nav.openRecord("artifacts", {
                    record: artifactRecord(destination),
                    from: placeName,
                  });
                }}
              >
                <SteadyProvider
                  context={WhiteboardNavigation}
                  value={noteLink.open}
                >
                  <SteadyProvider
                    context={PlanNavigation}
                    value={(id, options) => {
                      if (options?.promote) {
                        promoteRecord({
                          recordKind: "plan",
                          id,
                          ...(options.title && { title: options.title }),
                        });
                        return;
                      }
                      scope("all", "all", id);
                      nav.goTo("tickets");
                    }}
                  >
                    <SteadyProvider
                      context={ProjectNavigation}
                      value={(id) => {
                        scope("all", id);
                      }}
                    >
                      <SteadyProvider
                        context={DocumentNavigation}
                        value={(id, backLabel) => {
                          setDocumentTarget({
                            id,
                            key: ++documentTargetKey.current,
                          });
                          nav.openRecord("documents", {
                            record: id,
                            origin: {
                              label:
                                backLabel ??
                                (shownView === "tickets" && workspace.selected
                                  ? `Back to ${workspace.selected}`
                                  : null),
                              // The Plan's links name their actual return destination.
                              preferReturnCrumb:
                                shownView === "tickets" && !!backLabel,
                            },
                          });
                        }}
                      >
                        <SourceActivityContext.Provider value={sourceActivity}>
                          <SettingsStateProvider
                            active={shownView === "settings"}
                            onOpenPage={setSettingsSection}
                            needsPageRef={needsPageRef}
                          >
                            <SidebarProvider
                              open={!(chatSidebarFolded ?? sidebarFolded)}
                            >
                              <StatusLineBoundary>
                                <a
                                  className="skip-link"
                                  href="#main-content"
                                  onClick={(event) => {
                                    event.preventDefault();
                                    document
                                      .getElementById("main-content")
                                      ?.focus();
                                  }}
                                >
                                  Skip to content
                                </a>
                                <StatusLineRegion host={contentPanelHost}>
                                  <UpdatePrompt
                                    // About already shows the update inline. While nothing
                                    // can be saved, the card waits for the Retry.
                                    suppressed={
                                      (shownView === "settings" &&
                                        settingsSection === "about") ||
                                      editingBlockedReason(workspaceProblem) !==
                                        null
                                    }
                                  />
                                  <PageZoomStatus zoom={pageZoom} />
                                  <SourceShutdownNotice />
                                  <ExtensionRequest
                                    onAdded={() => {
                                      void sourceConnectionsChanged();
                                    }}
                                  />
                                  <PluginFolderRequest
                                    paused={
                                      pluginFolderReviewOpen ||
                                      chatConnectorDialogs > 0
                                    }
                                    onAdded={() => {
                                      void sourceConnectionsChanged();
                                      openView("settings");
                                      setSettingsSection("plugins");
                                      setPluginFolderRevision(
                                        (revision) => revision + 1,
                                      );
                                    }}
                                  />
                                  {createPlanMounted && (
                                    <NewPlanDialog
                                      open={creatingPlan}
                                      onOpenChange={setCreatingPlan}
                                      refresh={refresh}
                                      onCreated={(id) =>
                                        scope("all", "all", id)
                                      }
                                    />
                                  )}
                                  {paletteMounted && (
                                    <PagePalette
                                      pageZoom={pageZoom}
                                      inboxCommands={
                                        shownView === "inbox" && inboxSelection
                                          ? (() => {
                                              const entry =
                                                inboxSelection.kind === "entry"
                                                  ? inboxSelection.entry
                                                  : null;
                                              const reference =
                                                entry?.reference;
                                              const ticketReason =
                                                editingBlockedReason(
                                                  workspaceProblem,
                                                ) ??
                                                (!reference
                                                  ? "This Chat has no linked Ticket."
                                                  : null);
                                              const blocked =
                                                editingBlockedReason(
                                                  workspaceProblem,
                                                );
                                              const activeTicket = reference
                                                ? inboxTicket
                                                : undefined;
                                              const ticketActionReason =
                                                ticketReason ??
                                                ticketUnavailable(
                                                  reference
                                                    ? inboxRecord
                                                    : undefined,
                                                );
                                              // A reminder is the person's own, so Trash does not block it.
                                              const reminderActionReason =
                                                ticketReason ??
                                                ticketUnavailable(
                                                  reference
                                                    ? inboxRecord
                                                    : undefined,
                                                  { allowTrashed: true },
                                                );
                                              const isReview =
                                                entry?.kind === "status" &&
                                                entry.to_value === "In review";
                                              const primaryReason = isReview
                                                ? (ticketActionReason ??
                                                  (activeTicket?.status !==
                                                  "In review"
                                                    ? "This review is already resolved."
                                                    : activeTicket.source
                                                          ?.ownership ===
                                                          "external" &&
                                                        (activeTicket.source
                                                          .status_locked ||
                                                          !activeTicket.source.status_choices.includes(
                                                            "Done",
                                                          ))
                                                      ? "The source does not allow moving this Ticket to Done."
                                                      : null))
                                                : entry?.kind === "reminder"
                                                  ? reminderActionReason
                                                  : blocked;
                                              const primaryLabel =
                                                entry?.kind === "reminder"
                                                  ? "Clear reminder"
                                                  : entry?.kind === "status" &&
                                                      entry.to_value ===
                                                        "In review"
                                                    ? "Move to Done"
                                                    : "Mark read";
                                              const walking = [
                                                {
                                                  id: "inbox-next" as const,
                                                  label: "Next Inbox entry",
                                                  disabledReason: null,
                                                  run: () =>
                                                    requestInboxAction("next"),
                                                },
                                                {
                                                  id: "inbox-previous" as const,
                                                  label: "Previous Inbox entry",
                                                  disabledReason: null,
                                                  run: () =>
                                                    requestInboxAction(
                                                      "previous",
                                                    ),
                                                },
                                              ];
                                              // A Chat entry opens its Chat, which has no triage card.
                                              if (!entry) return walking;
                                              return [
                                                {
                                                  id: "inbox-primary" as const,
                                                  label: primaryLabel,
                                                  disabledReason: primaryReason,
                                                  run: () =>
                                                    requestInboxAction(
                                                      "primary",
                                                    ),
                                                },
                                                {
                                                  id: "inbox-reply" as const,
                                                  label: "Reply on this Ticket",
                                                  disabledReason:
                                                    ticketActionReason,
                                                  run: () =>
                                                    requestInboxAction("reply"),
                                                },
                                                {
                                                  id: "inbox-remind" as const,
                                                  label:
                                                    entry?.kind === "reminder"
                                                      ? "Snooze reminder"
                                                      : "Remind me on this Ticket",
                                                  disabledReason:
                                                    reminderActionReason,
                                                  run: () =>
                                                    requestInboxAction(
                                                      "remind",
                                                    ),
                                                },
                                                {
                                                  id: "inbox-read" as const,
                                                  label:
                                                    "Toggle Inbox read state",
                                                  disabledReason: blocked,
                                                  run: () =>
                                                    requestInboxAction("read"),
                                                },
                                                ...walking,
                                              ];
                                            })()
                                          : null
                                      }
                                      writeUpdate={
                                        shownView === "tickets" &&
                                        workspace.selected ===
                                          paletteReference &&
                                        editingBlockedReason(
                                          workspaceProblem,
                                        ) === null
                                          ? openTicketUpdate
                                          : null
                                      }
                                      memoryTickets={workspace.tickets}
                                      readyCount={counts?.ready ?? null}
                                      automationCount={
                                        counts?.runs_needing_you ?? null
                                      }
                                      page={
                                        shownGraphOrigin === null
                                          ? shownView
                                          : null
                                      }
                                      currentPlan={navigation.plan || null}
                                      workspaceGraphActive={
                                        shownGraphOrigin === WORKSPACE_GRAPH
                                      }
                                      createDisabledReason={
                                        createDisabledReason
                                      }
                                      create={(kind) => {
                                        if (
                                          editingBlockedReason(workspaceProblem)
                                        )
                                          return;
                                        if (kind === "ticket") {
                                          createTriggerRef.current =
                                            paletteReturn.current;
                                          setCreateStatus(undefined);
                                          setCreating(true);
                                        } else if (kind === "plan") {
                                          setCreatingPlan(true);
                                        } else if (kind === "capture")
                                          openCapture(paletteReturn.current);
                                        else {
                                          setNewChatRequest(
                                            (count) => count + 1,
                                          );
                                          openView("chats");
                                        }
                                      }}
                                      initialTicket={
                                        paletteTicket ??
                                        workspace.tickets.find(
                                          (ticket) =>
                                            ticket.reference ===
                                            paletteReference,
                                        ) ??
                                        null
                                      }
                                      reference={paletteReference}
                                      initialScope={paletteScope}
                                      projects={projects}
                                      plans={plans}
                                      refresh={reportChange}
                                      open={paletteOpen}
                                      returnFocus={paletteReturn}
                                      resolveReturnFocus={resolvePaletteFocus}
                                      onOpenChange={setPaletteOpen}
                                      go={goTo}
                                      addTicketToToday={addTicketToToday}
                                      openAgent={(agentId) =>
                                        openAgents({ page: "home", agentId })
                                      }
                                      workspaceNotice={
                                        deferredWorkspaceLabel
                                          ? {
                                              label: "Review workspace notice",
                                              run: showWorkspaceNotice,
                                            }
                                          : null
                                      }
                                      openFile={(file) => {
                                        // Files reads its place only when it opens.
                                        const commands =
                                          attachmentCommands.get();
                                        if (
                                          shownView === "attachments" &&
                                          shownGraphOrigin === null &&
                                          commands
                                        ) {
                                          commands.show(file);
                                          return;
                                        }
                                        nav.places.remember(
                                          "attachments",
                                          FILES_PLACE_KEY,
                                          {
                                            ...(nav.places.recall(
                                              "attachments",
                                              FILES_PLACE_KEY,
                                            ) ?? freshFilesPlace),
                                            open: file,
                                          },
                                        );
                                        nav.goTo("attachments");
                                      }}
                                      ticket={(reference, trashed) => {
                                        const from = placeName;
                                        nav.openRecord("tickets", {
                                          key: workspace.jump(
                                            reference,
                                            trashed,
                                          ),
                                          record: reference,
                                          from,
                                        });
                                      }}
                                    />
                                  )}
                                  <DeferredAgentPickerHost
                                    newAgent={() => openAgents({ page: "new" })}
                                    refresh={reportChange}
                                  />
                                </StatusLineRegion>
                                <div
                                  ref={workspaceRoot}
                                  className={
                                    shownView === "settings"
                                      ? "workspace settings-open"
                                      : "workspace"
                                  }
                                >
                                  {shownView === "settings" ? (
                                    <SettingsNav
                                      resolveReturnFocus={resolveSettingsFocus}
                                      selected={settingsSection}
                                      onSelect={setSettingsSection}
                                      {...(shownWayBack && {
                                        // Tickets: the step's open ticket, else its scope name.
                                        origin:
                                          shownWayBack.to === "tickets"
                                            ? ticketsWayBackName(
                                                shownWayBack.key,
                                                shownWayBack.record,
                                                projects,
                                                plans,
                                                shownWayBack.name,
                                              )
                                            : shownWayBack.name,
                                      })}
                                      onBack={() => {
                                        returnToSettingsEntry.current = true;
                                        setProjectSource(null);
                                        nav.back();
                                      }}
                                    />
                                  ) : (
                                    <WorkspaceSidebar
                                      chatSidebarFolded={chatSidebarFolded}
                                      onToggleChatSidebar={toggleChatSidebar}
                                      restoreScroll={restoreSidebarScroll}
                                      rememberScroll={rememberSidebarScroll}
                                      resolveReturnFocus={
                                        resolveNavigationFocus
                                      }
                                      onOpenPalette={openPaletteFrom}
                                      onPreloadView={preloadDestination}
                                      createDisabledReason={
                                        createDisabledReason
                                      }
                                      counts={counts}
                                      lists={sidebarLists}
                                      projectRead={projectRead}
                                      planRead={planRead}
                                      view={view}
                                      workflowProject={
                                        view === "workflow"
                                          ? nav.place.key
                                          : null
                                      }
                                      agentRoute={sidebarAgentRoute}
                                      onOpenAgents={openAgents}
                                      workspaceGraphOpen={
                                        graphOrigin === WORKSPACE_GRAPH
                                      }
                                      setView={openFromSidebar}
                                      projects={projects}
                                      plans={plans}
                                      scope={scopeFromSidebar}
                                      navigation={navigation}
                                      onError={workspace.setError}
                                      onProjectChange={
                                        workspace.refreshCurrentScope
                                      }
                                      onProjectCommitted={
                                        workspace.patchProject
                                      }
                                      setCreating={createFromSidebar}
                                      createTriggerRef={createTriggerRef}
                                    />
                                  )}
                                  <main
                                    id="main-content"
                                    tabIndex={-1}
                                    className="content-panel"
                                    ref={setContentPanel}
                                  >
                                    <OverlayBoundary element={contentPanel}>
                                      <BandSlot open={bandReserved}>
                                        {workspaceBand}
                                      </BandSlot>
                                      {deferredWorkspaceLabel && (
                                        <span role="status" className="sr-only">
                                          {deferredWorkspaceLabel}
                                        </span>
                                      )}
                                      {/* Views without a pane of their own post here. */}
                                      <StatusLineRegion>
                                        <ShellSlotProvider
                                          notice={shellNotice}
                                          nav={shellNav}
                                          crumb={shellCrumb}
                                        >
                                          {error && (
                                            // A local preference could not be saved: a failure
                                            // on the status line, until dismissed or a later
                                            // save works; a list load never clears it.
                                            <PreferenceFailure
                                              message={error}
                                              onDismiss={() =>
                                                workspace.setError("")
                                              }
                                            />
                                          )}
                                          {createTicketMounted && (
                                            <CreateTicketDialog
                                              key={`new-ticket:${recoveryGeneration}`}
                                              open={creating}
                                              onOpenChange={(next) => {
                                                // The passage is consumed by the draft once.
                                                if (!next) {
                                                  setCreateSeed(null);
                                                  setCreateType(undefined);
                                                }
                                                setCreating(next);
                                              }}
                                              triggerRef={createTriggerRef}
                                              navigation={navigation}
                                              {...(createStatus && {
                                                initialStatus: createStatus,
                                              })}
                                              initialType={createType}
                                              {...(createSeed && {
                                                seed: createSeed,
                                              })}
                                              projects={projects}
                                              plans={plans}
                                              create={createTicket}
                                            />
                                          )}
                                          {projectSource?.mode === "review" && (
                                            <ConnectProjectSource
                                              projectId={
                                                projectSource.projectId
                                              }
                                              closing={
                                                projectSource.closing ?? false
                                              }
                                              {...(sourceProject?.remote && {
                                                projectRemote:
                                                  sourceProject.remote,
                                              })}
                                              {...(projectSource.connection && {
                                                connection:
                                                  projectSource.connection,
                                              })}
                                              resumeAfterSetup={
                                                projectSource.resumed ?? false
                                              }
                                              onClose={() =>
                                                setProjectSource(null)
                                              }
                                              onSetup={setupProjectSource}
                                              onConnected={() =>
                                                void reportChange()
                                              }
                                              fallbackFocus={() => contentPanel}
                                              {...(sourceProject && {
                                                onEditRemote: () =>
                                                  setProjectSource({
                                                    mode: "edit_remote",
                                                    projectId: sourceProject.id,
                                                    opening: Symbol(),
                                                  }),
                                              })}
                                            />
                                          )}
                                          {projectSource?.mode ===
                                            "edit_remote" &&
                                            sourceProject && (
                                              <ProjectFormDialog
                                                project={sourceProject}
                                                open={!projectSource.exit}
                                                resolveReturnFocus={() =>
                                                  projectSource.exit ===
                                                  "archived"
                                                    ? contentPanel
                                                    : null
                                                }
                                                onOpenChange={(open) =>
                                                  !open &&
                                                  setProjectSource((current) =>
                                                    current === projectSource
                                                      ? {
                                                          ...current,
                                                          exit: "close",
                                                        }
                                                      : current,
                                                  )
                                                }
                                                onSaved={(project) => {
                                                  void reportChange();
                                                  if (project.remote)
                                                    setProjectSource(
                                                      (current) =>
                                                        current?.mode ===
                                                          "edit_remote" &&
                                                        current.opening ===
                                                          projectSource.opening &&
                                                        current.exit !==
                                                          "archived"
                                                          ? {
                                                              ...current,
                                                              exit: "review",
                                                            }
                                                          : current,
                                                    );
                                                }}
                                                onExitComplete={() =>
                                                  setProjectSource(
                                                    (current) => {
                                                      if (
                                                        current?.mode !==
                                                          "edit_remote" ||
                                                        current.opening !==
                                                          projectSource.opening
                                                      )
                                                        return current;
                                                      return current.exit ===
                                                        "review"
                                                        ? {
                                                            mode: "review",
                                                            projectId:
                                                              current.projectId,
                                                          }
                                                        : null;
                                                    },
                                                  )
                                                }
                                              />
                                            )}
                                          <ViewRegion
                                            page={`${shownView}:${shownGraphOrigin ?? ""}:${guideShown ? "first-run" : hideForFirstRunPending ? "pending" : ""}`}
                                          >
                                            {shownView === "settings" &&
                                              shownGraphOrigin === null && (
                                                <SettingsView
                                                  selected={settingsSection}
                                                  pluginFolderRevision={
                                                    pluginFolderRevision
                                                  }
                                                  onPluginFolderReviewChange={
                                                    setPluginFolderReviewOpen
                                                  }
                                                  instructionProjectId={
                                                    instructionProjectId
                                                  }
                                                  workflowProjects={projects}
                                                  workflowTab={workflowTab}
                                                  workflowField={workflowField}
                                                  workflowDestination={
                                                    workflowDestination
                                                  }
                                                  workflowStatusEdit={
                                                    workflowStatusEdit
                                                  }
                                                  workflowStatusVisit={
                                                    workflowStatusVisit
                                                  }
                                                  onWorkflowStatusEditConsumed={() =>
                                                    setWorkflowStatusEdit(
                                                      undefined,
                                                    )
                                                  }
                                                  syncSetupProvider={
                                                    syncSetupProvider
                                                  }
                                                  sourceControlTarget={
                                                    sourceControlTarget
                                                  }
                                                  onSelect={setSettingsSection}
                                                  onOpenAutomations={() =>
                                                    nav.goTo("automations")
                                                  }
                                                  onRestore={replaceWorkspace}
                                                  onWorkspaceReplaced={
                                                    discardChatWorkspace
                                                  }
                                                  onSourcesChanged={
                                                    sourceConnectionsChanged
                                                  }
                                                  onProjectLinked={(
                                                    projectId,
                                                    connection,
                                                  ) => {
                                                    void reportChange();
                                                    reviewProjectSource(
                                                      projectId,
                                                      connection,
                                                    );
                                                  }}
                                                  {...(pendingSourceSetup && {
                                                    projectSourceSetup:
                                                      pendingSourceSetup,
                                                    onProjectSourceSaved:
                                                      finishProjectSourceSetup,
                                                    onProjectSourceCancel:
                                                      () => {
                                                        setProjectSource(null);
                                                        nav.back();
                                                      },
                                                  })}
                                                />
                                              )}
                                            {shownView === "artifacts" &&
                                              shownGraphOrigin === null && (
                                                <ArtifactsPage
                                                  places={nav.places}
                                                  record={preparedPlace.record}
                                                  target={artifactTarget}
                                                  onRecord={nav.walk}
                                                  onOpenChat={(id) =>
                                                    nav.openRecord("chats", {
                                                      key: id,
                                                    })
                                                  }
                                                  links={{
                                                    ticket: (reference) => {
                                                      openExternal(reference);
                                                      nav.openRecord(
                                                        "tickets",
                                                        {
                                                          key: ticketsKey,
                                                          record: reference,
                                                          from: placeName,
                                                        },
                                                      );
                                                    },
                                                    plan: (id) => {
                                                      scope("all", "all", id);
                                                      nav.goTo("tickets");
                                                    },
                                                    document: (id) => {
                                                      setDocumentTarget({
                                                        id,
                                                        key: ++documentTargetKey.current,
                                                      });
                                                      nav.openRecord(
                                                        "documents",
                                                        { record: id },
                                                      );
                                                    },
                                                  }}
                                                />
                                              )}
                                            {filesMounted && (
                                              <div
                                                className="management-host"
                                                hidden={!filesShown}
                                              >
                                                <Kept
                                                  key={`files:${launches}`}
                                                  shown={filesShown}
                                                  asLeft
                                                >
                                                  <AttachmentLibrary
                                                    active={filesShown}
                                                    places={nav.places}
                                                    onCommandsChange={
                                                      attachmentCommands.set
                                                    }
                                                    onOpenPlan={(id) => {
                                                      scope("all", "all", id);
                                                      nav.goTo("tickets");
                                                    }}
                                                  />
                                                </Kept>
                                              </div>
                                            )}
                                            {whiteboardsMounted && (
                                              <div
                                                className="management-host"
                                                hidden={!whiteboardsShown}
                                              >
                                                <Kept
                                                  key={`whiteboards:${launches}`}
                                                  shown={whiteboardsShown}
                                                  asLeft
                                                >
                                                  <DraftRecoveryGate>
                                                    <Whiteboards
                                                      board={shownBoard}
                                                      onBoard={openBoard}
                                                      active={whiteboardsShown}
                                                      target={noteLink.target}
                                                    />
                                                  </DraftRecoveryGate>
                                                </Kept>
                                              </div>
                                            )}
                                            {projectsMounted && (
                                              <div
                                                className="management-host"
                                                hidden={
                                                  !projectsShown ||
                                                  shownGraphOrigin !== null
                                                }
                                              >
                                                <ChatFeatureWhileShown
                                                  shown={
                                                    projectsShown &&
                                                    shownGraphOrigin === null
                                                  }
                                                >
                                                  <Kept
                                                    shown={
                                                      projectsShown &&
                                                      shownGraphOrigin === null
                                                    }
                                                  >
                                                    <Projects
                                                      projects={projects}
                                                      archived={
                                                        shownView ===
                                                        "archived-projects"
                                                      }
                                                      onArchivedChange={(
                                                        archived,
                                                      ) =>
                                                        nav.goTo(
                                                          archived
                                                            ? "archived-projects"
                                                            : "projects",
                                                        )
                                                      }
                                                      loading={
                                                        workspace.projectsWaiting
                                                      }
                                                      known={
                                                        workspace.projectsKnown
                                                      }
                                                      failure={
                                                        workspace.projectsFailure
                                                      }
                                                      retry={
                                                        workspace.retryProjects
                                                      }
                                                      onChange={
                                                        workspace.refreshCurrentScope
                                                      }
                                                      onProjectCommitted={
                                                        workspace.patchProject
                                                      }
                                                      onConnectSource={
                                                        reviewProjectSource
                                                      }
                                                      createDisabledReason={
                                                        createDisabledReason
                                                      }
                                                      onOpenTickets={(item) => {
                                                        scope("all", item.id);
                                                      }}
                                                      onShowUnassigned={() => {
                                                        scope(
                                                          "all",
                                                          "unlinked",
                                                        );
                                                      }}
                                                    />
                                                  </Kept>
                                                </ChatFeatureWhileShown>
                                              </div>
                                            )}
                                            {(shownView === "plans" ||
                                              shownView === "archived-plans") &&
                                              shownGraphOrigin === null && (
                                                <PlanList
                                                  plans={plans}
                                                  known={workspace.plansKnown}
                                                  failure={
                                                    workspace.plansFailure
                                                  }
                                                  retry={workspace.refreshPlans}
                                                  archived={
                                                    shownView ===
                                                    "archived-plans"
                                                  }
                                                  onOpen={(id) =>
                                                    scope("all", "all", id)
                                                  }
                                                  onArchivedChange={(
                                                    archived,
                                                  ) =>
                                                    nav.goTo(
                                                      archived
                                                        ? "archived-plans"
                                                        : "plans",
                                                    )
                                                  }
                                                  refresh={refresh}
                                                />
                                              )}
                                            {documentsMounted && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownView !== "documents" ||
                                                  shownGraphOrigin !== null
                                                }
                                              >
                                                <Kept
                                                  key={`documents:${recoveryGeneration}`}
                                                  shown={
                                                    shownView === "documents" &&
                                                    shownGraphOrigin === null
                                                  }
                                                  inUse={capture}
                                                >
                                                  <Documents
                                                    places={nav.places}
                                                    onCommandsChange={
                                                      documentCommands.set
                                                    }
                                                    active={
                                                      shownView ===
                                                        "documents" &&
                                                      shownGraphOrigin === null
                                                    }
                                                    listRequest={
                                                      documentListRequest
                                                    }
                                                    target={documentTarget}
                                                    // The step takes the Document opened
                                                    // from the list, as it takes a ticket.
                                                    onOpened={(id) => {
                                                      if (
                                                        shownView ===
                                                        "documents"
                                                      )
                                                        walk(id);
                                                    }}
                                                    onDropped={() => {
                                                      if (
                                                        shownView ===
                                                        "documents"
                                                      )
                                                        walk(null);
                                                    }}
                                                    backLabel={
                                                      shownWayBack?.label ??
                                                      "Back to Documents"
                                                    }
                                                    preferReturnCrumb={
                                                      shownWayBack?.preferReturnCrumb ??
                                                      false
                                                    }
                                                    capture={capture}
                                                    onCapture={() =>
                                                      openCapture()
                                                    }
                                                    currentTicket={
                                                      shownView === "tickets"
                                                        ? workspace.selected
                                                        : null
                                                    }
                                                    onOpenPlan={(id) => {
                                                      // Leaving through a link ends the return trip.
                                                      nav.clearWayBack();
                                                      scope("all", "all", id);
                                                      nav.goTo("tickets");
                                                    }}
                                                    onOpenTicket={(
                                                      reference,
                                                    ) => {
                                                      nav.clearWayBack();
                                                      openExternal(reference);
                                                      nav.openRecord(
                                                        "tickets",
                                                        {
                                                          key: ticketsKey,
                                                          record: reference,
                                                          from: placeName,
                                                        },
                                                      );
                                                    }}
                                                    onDocumentClose={() => {
                                                      // Only a reader that was opened from
                                                      // somewhere names a place to return to.
                                                      if (nav.wayBack)
                                                        nav.back();
                                                      else walk(null);
                                                    }}
                                                    onCaptureClose={
                                                      closeCapture
                                                    }
                                                  />
                                                </Kept>
                                              </div>
                                            )}
                                            {shownWorkspaceGraphMounted && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownGraphOrigin !==
                                                  WORKSPACE_GRAPH
                                                }
                                              >
                                                <Kept
                                                  shown={
                                                    shownGraphOrigin ===
                                                    WORKSPACE_GRAPH
                                                  }
                                                >
                                                  <WorkspaceGraph
                                                    projects={projects}
                                                    planId={
                                                      shownWorkspaceGraphPlan
                                                    }
                                                    active={
                                                      shownGraphOrigin ===
                                                      WORKSPACE_GRAPH
                                                    }
                                                    revision={revision}
                                                    onBack={() => {
                                                      nav.closeGraph(
                                                        "workspace",
                                                      );
                                                    }}
                                                    onFocus={(id) => {
                                                      // From the workspace: all connections.
                                                      nav.showGraph(id, {
                                                        dependencies: false,
                                                      });
                                                    }}
                                                    onOpen={openGraphItem}
                                                  />
                                                </Kept>
                                              </div>
                                            )}
                                            {shownLocalGraphOrigin && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownGraphOrigin !==
                                                  shownLocalGraphOrigin
                                                }
                                              >
                                                <Kept
                                                  key={`${shownLocalGraphOrigin}:${shownGraphDependencies}`}
                                                  shown={
                                                    shownGraphOrigin ===
                                                    shownLocalGraphOrigin
                                                  }
                                                >
                                                  <ContextGraph
                                                    active={
                                                      shownGraphOrigin ===
                                                      shownLocalGraphOrigin
                                                    }
                                                    origin={
                                                      shownLocalGraphOrigin
                                                    }
                                                    dependencies={
                                                      shownGraphDependencies
                                                    }
                                                    revision={revision}
                                                    projects={projects}
                                                    plans={plans}
                                                    {...(shownWorkspaceGraphOpen && {
                                                      originLabel:
                                                        "Workspace graph",
                                                    })}
                                                    onBack={(origin) => {
                                                      nav.closeGraph("local");
                                                      if (
                                                        shownWorkspaceGraphOpen
                                                      )
                                                        nav.showGraph(
                                                          WORKSPACE_GRAPH,
                                                        );
                                                      else if (origin)
                                                        openGraphItem(origin);
                                                      else nav.showGraph(null);
                                                    }}
                                                    onOpen={openGraphItem}
                                                    onOpenTicket={(
                                                      reference,
                                                    ) => {
                                                      nav.keepGraph(() => {
                                                        nav.showGraph(null);
                                                        openExternal(reference);
                                                        nav.openRecord(
                                                          "tickets",
                                                          {
                                                            key: ticketsKey,
                                                            record: reference,
                                                          },
                                                        );
                                                      });
                                                    }}
                                                  />
                                                </Kept>
                                              </div>
                                            )}
                                            {chatsMounted && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownView !== "chats" ||
                                                  shownGraphOrigin !== null
                                                }
                                              >
                                                <ChatFeatureWhileShown
                                                  shown={
                                                    shownView === "chats" &&
                                                    shownGraphOrigin === null
                                                  }
                                                >
                                                  <Kept
                                                    key={chatWorkspace}
                                                    shown={
                                                      shownView === "chats" &&
                                                      shownGraphOrigin === null
                                                    }
                                                  >
                                                    <ChatsView
                                                      newChatRequest={
                                                        newChatRequest
                                                      }
                                                      projects={projects}
                                                      plans={plans}
                                                      active={
                                                        shownView === "chats" &&
                                                        shownGraphOrigin ===
                                                          null
                                                      }
                                                      onOpenChatChange={
                                                        noteOpenChat
                                                      }
                                                      // A ticket beside a Chat is a step of
                                                      // the window history, tied to that Chat.
                                                      beside={
                                                        shownView === "chats"
                                                          ? preparedPlace.record
                                                          : null
                                                      }
                                                      besideChat={
                                                        shownView === "chats"
                                                          ? preparedPlace.key
                                                          : null
                                                      }
                                                      onBeside={(
                                                        reference,
                                                        how,
                                                        chatId,
                                                      ) => {
                                                        if (
                                                          shownView !== "chats"
                                                        )
                                                          return;
                                                        if (
                                                          reference &&
                                                          how === "open"
                                                        )
                                                          nav.openRecord(
                                                            "chats",
                                                            {
                                                              ...(chatId && {
                                                                key: chatId,
                                                              }),
                                                              record: reference,
                                                            },
                                                          );
                                                        else nav.walk(null);
                                                      }}
                                                    />
                                                  </Kept>
                                                </ChatFeatureWhileShown>
                                              </div>
                                            )}
                                            {shownView === "today" &&
                                              shownGraphOrigin === null &&
                                              !hideForFirstRunPending && (
                                                <Today
                                                  onNewAgent={() =>
                                                    openAgents({
                                                      page: "new",
                                                      planning: true,
                                                    })
                                                  }
                                                  migrationHint={(day) =>
                                                    hintDay === day && (
                                                      <TodayQueueHint
                                                        onDismiss={() =>
                                                          setHintDay(null)
                                                        }
                                                        onShow={() =>
                                                          goTo("all")
                                                        }
                                                      />
                                                    )
                                                  }
                                                  focusWork={todayWork}
                                                  projects={projects}
                                                  plans={plans}
                                                  onOpenRecord={({
                                                    kind,
                                                    id,
                                                  }) => {
                                                    switch (kind) {
                                                      case "ticket":
                                                        nav.openRecord(
                                                          "tickets",
                                                          {
                                                            key: ticketsKey,
                                                            record: id,
                                                          },
                                                        );
                                                        break;
                                                      case "plan":
                                                        scope("all", "all", id);
                                                        break;
                                                      case "chat":
                                                        nav.openRecord(
                                                          "chats",
                                                          {
                                                            key: id,
                                                            record: null,
                                                          },
                                                        );
                                                        chat.requestChat({
                                                          kind: "open",
                                                          chatId: id,
                                                          retention: "active",
                                                        });
                                                        break;
                                                      case "document":
                                                        setDocumentTarget({
                                                          id,
                                                          key: ++documentTargetKey.current,
                                                        });
                                                        nav.openRecord(
                                                          "documents",
                                                          { record: id },
                                                        );
                                                        break;
                                                      case "artifact":
                                                        nav.openRecord(
                                                          "artifacts",
                                                          { record: id },
                                                        );
                                                        break;
                                                      case "whiteboard":
                                                        nav.openRecord(
                                                          "whiteboards",
                                                          { record: id },
                                                        );
                                                        break;
                                                    }
                                                  }}
                                                  disabledReason={
                                                    createDisabledReason
                                                  }
                                                  onOpenTicket={(reference) =>
                                                    nav.openRecord("tickets", {
                                                      key: ticketsKey,
                                                      record: reference,
                                                    })
                                                  }
                                                />
                                              )}
                                            {shownView === "agents" && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownGraphOrigin !== null
                                                }
                                              >
                                                <ChatPresentationVisible
                                                  value={
                                                    shownGraphOrigin === null
                                                  }
                                                >
                                                  <AgentsView
                                                    projects={projects}
                                                    route={agentRouteOf(
                                                      preparedPlace.key,
                                                    )}
                                                    onRoute={openAgents}
                                                    onMissing={
                                                      discardUnavailableAgent
                                                    }
                                                    onPlanningAgent={async (
                                                      agent,
                                                    ) => {
                                                      const settings =
                                                        await planningClient.settings();
                                                      const harness =
                                                        agent.runs_with.harness;
                                                      await planningClient.settings(
                                                        {
                                                          ...settings,
                                                          helper: {
                                                            kind: "agent",
                                                            id: agent.id,
                                                          },
                                                          fallback_app: harness,
                                                          weekday:
                                                            settings.weekday &&
                                                            harness !==
                                                              "antigravity",
                                                        },
                                                      );
                                                      openView("today");
                                                    }}
                                                    onOpenChats={() =>
                                                      openView("chats")
                                                    }
                                                    onOpenAutomations={() =>
                                                      openView("automations")
                                                    }
                                                  />
                                                </ChatPresentationVisible>
                                              </div>
                                            )}
                                            {shownView === "workflow" &&
                                              shownGraphOrigin === null && (
                                                <WorkflowPage
                                                  projects={projects}
                                                  known={
                                                    workspace.projectsKnown
                                                  }
                                                  projectId={preparedPlace.key}
                                                  opened={
                                                    workflowStep?.projectId ===
                                                    preparedPlace.key
                                                      ? workflowStep.step
                                                      : undefined
                                                  }
                                                  onTickets={(id) =>
                                                    scope("all", id)
                                                  }
                                                />
                                              )}
                                            {shownView === "automations" && (
                                              <div
                                                className="context-view-wrapper"
                                                hidden={
                                                  shownGraphOrigin !== null
                                                }
                                              >
                                                <ChatPresentationVisible
                                                  value={
                                                    shownGraphOrigin === null
                                                  }
                                                >
                                                  <AutomationsView
                                                    openAutomation={
                                                      automationTarget
                                                    }
                                                    onAutomationOpened={() =>
                                                      setAutomationTarget(null)
                                                    }
                                                    openRun={runTarget}
                                                    onRunOpened={() =>
                                                      setRunTarget(null)
                                                    }
                                                  />
                                                </ChatPresentationVisible>
                                              </div>
                                            )}
                                            <div
                                              className="management-host"
                                              hidden={
                                                !ticketsShown ||
                                                hideForFirstRunPending
                                              }
                                            >
                                              <ChatFeatureWhileShown
                                                shown={
                                                  ticketsShown ||
                                                  (preserveInbox &&
                                                    shownGraphOrigin === null)
                                                }
                                              >
                                                <Kept
                                                  key={`tickets:${recoveryGeneration}`}
                                                  shown={ticketsShown}
                                                  inUse={
                                                    preserveInbox &&
                                                    shownGraphOrigin === null
                                                  }
                                                >
                                                  <SteadyProvider
                                                    context={
                                                      TicketCommandContext
                                                    }
                                                    value={(
                                                      scope,
                                                      reference,
                                                      origin,
                                                    ) => {
                                                      paletteReturn.current =
                                                        origin ??
                                                        (document.activeElement instanceof
                                                        HTMLElement
                                                          ? document.activeElement
                                                          : null);
                                                      setPaletteReference(
                                                        reference,
                                                      );
                                                      setPaletteScope(scope);
                                                      setPaletteOpen(true);
                                                    }}
                                                  >
                                                    {guideShown && (
                                                      <StartPage
                                                        projects={projects}
                                                        guide={
                                                          <FirstRunGuide
                                                            disabledReason={
                                                              createDisabledReason
                                                            }
                                                            onCreate={(
                                                              trigger,
                                                            ) => {
                                                              createTriggerRef.current =
                                                                trigger;
                                                              setCreateStatus(
                                                                undefined,
                                                              );
                                                              setCreating(true);
                                                            }}
                                                          />
                                                        }
                                                      />
                                                    )}
                                                    <InboxTriageProvider
                                                      active={
                                                        shownView === "inbox"
                                                      }
                                                      preserveSelection={
                                                        preserveInbox
                                                      }
                                                      onSelectionChange={
                                                        setInboxSelection
                                                      }
                                                      onDismiss={() =>
                                                        nav.places.forget(
                                                          "inbox",
                                                          "inbox",
                                                        )
                                                      }
                                                    >
                                                      <TicketWorkspaceView
                                                        workspace={workspace}
                                                        bulk={bulk}
                                                        fullWidthRequest={
                                                          fullWidthTicketRequest
                                                        }
                                                        wayBack={
                                                          shownWayBack
                                                            ? {
                                                                name: shownWayBack.name,
                                                                back: nav.back,
                                                              }
                                                            : undefined
                                                        }
                                                        projectNotice={
                                                          scopedProject &&
                                                          !scopedProject.archived ? (
                                                            <LazyProjectRemoteNote
                                                              project={
                                                                scopedProject
                                                              }
                                                              sourceRevision={
                                                                sourceRevision
                                                              }
                                                              onConnectSource={
                                                                reviewProjectSource
                                                              }
                                                              onProjectChange={() =>
                                                                void reportChange()
                                                              }
                                                            />
                                                          ) : null
                                                        }
                                                        hidden={
                                                          ((firstRun ||
                                                            hideForFirstRunPending) &&
                                                            shownView ===
                                                              "tickets") ||
                                                          (shownView !==
                                                            "tickets" &&
                                                            shownView !==
                                                              "inbox") ||
                                                          shownGraphOrigin !==
                                                            null
                                                        }
                                                        coldStartSkeleton={
                                                          coldStartTicketSkeleton
                                                        }
                                                        holdColdSkeleton={
                                                          coldStartTicketSkeleton &&
                                                          firstRunPending
                                                        }
                                                        onColdStartSkeletonDone={
                                                          clearColdStartTicketSkeleton
                                                        }
                                                        inboxTarget={
                                                          inboxTarget
                                                        }
                                                        {...(shownView ===
                                                          "inbox" && {
                                                          inboxBesideRecord:
                                                            preparedPlace.record,
                                                          inboxBesideChat:
                                                            preparedPlace.key,
                                                          onCloseInboxBeside:
                                                            closeInboxBeside,
                                                        })}
                                                        // The Inbox is a triage split: entries open
                                                        // beside it, without leaving the view (S6).
                                                        {...((shownView ===
                                                          "inbox" ||
                                                          preserveInbox) && {
                                                          inbox: (
                                                            <Inbox
                                                              places={
                                                                nav.places
                                                              }
                                                              active={
                                                                shownView ===
                                                                "inbox"
                                                              }
                                                              revision={
                                                                revision
                                                              }
                                                              selected={
                                                                workspace.selected
                                                              }
                                                              onBrowse={() =>
                                                                goTo("all")
                                                              }
                                                              select={(
                                                                reference,
                                                                noteId,
                                                              ) => {
                                                                setInboxTarget(
                                                                  noteId &&
                                                                    reference
                                                                    ? {
                                                                        reference,
                                                                        id: noteId,
                                                                        key: Date.now(),
                                                                      }
                                                                    : null,
                                                                );
                                                                setSelected(
                                                                  reference,
                                                                );
                                                              }}
                                                            />
                                                          ),
                                                        })}
                                                        onCreate={(
                                                          trigger,
                                                          status,
                                                          type,
                                                        ) => {
                                                          createTriggerRef.current =
                                                            trigger;
                                                          setCreateStatus(
                                                            status,
                                                          );
                                                          setCreateType(type);
                                                          setCreating(true);
                                                        }}
                                                      />
                                                    </InboxTriageProvider>
                                                  </SteadyProvider>
                                                </Kept>
                                              </ChatFeatureWhileShown>
                                            </div>
                                          </ViewRegion>
                                        </ShellSlotProvider>
                                      </StatusLineRegion>
                                    </OverlayBoundary>
                                  </main>
                                </div>
                              </StatusLineBoundary>
                            </SidebarProvider>
                          </SettingsStateProvider>
                        </SourceActivityContext.Provider>
                        <ScratchMoveHost />
                      </SteadyProvider>
                    </SteadyProvider>
                  </SteadyProvider>
                </SteadyProvider>
              </ArtifactLinks>
            </SteadyProvider>
          </ShellNavigation>
        </SaveAsArtifactProvider>
      </PageNavigation>
    </MainObjectTabsProvider>
  );
}

/**
 * A preference that could not be saved, as a failure on the status line of
 * the view (P6): it stays until the person dismisses it or a later save
 * works, which unmounts this and takes the line away.
 */
function PreferenceFailure({
  message,
  onDismiss,
}: {
  message: string;
  onDismiss: () => void;
}) {
  const line = useStatusLine();
  const dismissed = useRef(onDismiss);
  useEffect(() => {
    dismissed.current = onDismiss;
  });
  useEffect(() => {
    line.show({
      tone: "error",
      message,
      onDismiss: () => dismissed.current(),
    });
    return () => line.dismiss();
  }, [line, message]);
  return null;
}

/** The pages a view can jump to: an Automation, its run and a Project's workflow. */
function PageNavigation({
  run,
  automation,
  workflow,
  children,
}: {
  run: (runId: string) => void;
  automation: (automationId: string) => void;
  workflow: NavigateWorkflow;
  children: ReactNode;
}) {
  return (
    <SteadyProvider context={RunNavigation} value={run}>
      <SteadyProvider context={AutomationNavigation} value={automation}>
        <SteadyProvider context={WorkflowNavigation} value={workflow}>
          {children}
        </SteadyProvider>
      </SteadyProvider>
    </SteadyProvider>
  );
}

/** The shell's two ways out of a view: a context graph, and one Settings page. */
function ShellNavigation({
  showTodayWork,
  graph,
  settings,
  views,
  setup,
  pausePluginFolderRequests,
  children,
}: {
  showTodayWork: (reference: string) => void;
  graph: NonNullable<ContextType<typeof ContextGraphNavigation>>;
  settings: NavigateSettings;
  views: (view: "agents" | "automations") => void;
  /** What Set up ticketd starts outside Settings. */
  setup: SetupActions;
  pausePluginFolderRequests: () => () => void;
  children: ReactNode;
}) {
  const newTicket = useSteady(setup.newTicket);
  const startChat = useSteady(setup.startChat);
  const { newTicketDisabledReason } = setup;
  const actions = useMemo(
    () => ({ newTicket, startChat, newTicketDisabledReason }),
    [newTicket, startChat, newTicketDisabledReason],
  );
  return (
    <SteadyProvider context={SettingsNavigation} value={settings}>
      <SteadyProvider context={ViewNavigation} value={views}>
        <SetupActionsContext.Provider value={actions}>
          <SteadyProvider context={ContextGraphNavigation} value={graph}>
            <TodayMenusContext.Provider value={!newTicketDisabledReason}>
              <SteadyProvider
                context={TodayWorkNavigation}
                value={showTodayWork}
              >
                <PausePluginFolderRequests value={pausePluginFolderRequests}>
                  {children}
                </PausePluginFolderRequests>
              </SteadyProvider>
            </TodayMenusContext.Provider>
          </SteadyProvider>
        </SetupActionsContext.Provider>
      </SteadyProvider>
    </SteadyProvider>
  );
}
