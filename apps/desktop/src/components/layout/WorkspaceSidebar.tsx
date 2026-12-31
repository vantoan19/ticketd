import { Spinner } from "@/components/ui/spinner";
import { FoldingGroup } from "./FoldingGroup";
import { useMoreBelow } from "./use-folded-rows";
import { orderSidebarList } from "./sidebar-list-order";
import { SidebarList, SidebarRecordLabel } from "./SidebarList";
import {
  sidebarListRead,
  type SidebarListRead,
  type SidebarLists,
} from "./use-sidebar-lists";
import { useInboxBadge } from "@/features/tickets/use-inbox-attention";
import { GROUPED_CONFLICTS, useSyncStatus } from "@/features/sync/sync-status";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { usePlanProgress } from "@/features/plans/plan-progress-read";
import { StatusLineRegion } from "@/components/ui/status-line";
import { PlanRing } from "@/features/plans/PlanProgress";
import { PlanRowMenu } from "@/features/plans/PlanRowMenu";
import { ProjectSidebarMenu } from "@/features/projects/ProjectSidebarMenu";
import {
  Sidebar,
  SidebarHeader,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarMenu,
  SidebarMenuItem,
  SidebarMenuButton,
} from "@/components/ui/sidebar";
import { useSidebar } from "@/components/ui/use-sidebar";
import { formatCount } from "@/lib/format";
import { CrossfadeText } from "@/components/ui/motion";
import { Tooltip } from "@/components/ui/tooltip";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import type { Project } from "@/lib/api/client";
import type { SidebarCounts } from "@/lib/api/counts";
import {
  memo,
  useCallback,
  useId,
  useMemo,
  type ReactElement,
  type RefObject,
} from "react";
import { setPreference, useSidebarFolded } from "@/lib/preferences";
import { SidebarSettingsButton } from "@/components/layout/SidebarSettingsButton";
import { SidebarSyncStatus } from "@/features/sync-status/SidebarSyncStatus";
import {
  useChatOverview,
  useChatRequests,
} from "@/features/chats/chat-contexts";
import { SidebarAgents } from "./SidebarAgents";
import type { AgentRoute } from "@/features/agents/route";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { lazyView } from "@/lib/lazy-view";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import type {
  CollapsedGroupEntry,
  SidebarNavAction,
} from "@/components/layout/SidebarMenus";
import { inboxClient } from "@/lib/api/inbox";
import { useInboxAction } from "@/features/tickets/use-inbox-action";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";

/** The content pane, where the status line posts for the whole window. */
const mainPane = {
  get current() {
    return document.getElementById("main-content");
  },
  set current(_element: HTMLElement | null) {},
};

const LazySidebarNavRows = lazyView(() =>
  import("@/components/layout/SidebarMenus").then(
    (module) => module.SidebarNavRows,
  ),
);

const preloadSidebarNavRows = () =>
  LazySidebarNavRows.isLoaded() ? undefined : LazySidebarNavRows.preload();

function CollapsedGroupMenuFallback({
  label,
  icon,
  entries,
  manage,
}: {
  label: string;
  icon: DesktopIconName;
  entries: CollapsedGroupEntry[];
  manage: { label: string; current: boolean; onSelect: () => void };
}) {
  const current = entries.find((entry) => entry.active);
  const name = current ? `${label}, ${current.name}` : label;
  return (
    <SidebarMenuItem>
      <Tooltip content={name} side="right">
        <SidebarMenuButton
          isActive={!!current || manage.current}
          aria-label={name}
        >
          <DesktopIcon name={icon} />
        </SidebarMenuButton>
      </Tooltip>
    </SidebarMenuItem>
  );
}

const GroupMenu = lazyView(
  () =>
    import("@/components/layout/SidebarMenus").then(
      (module) => module.CollapsedGroupMenu,
    ),
  CollapsedGroupMenuFallback,
);

/**
 * A sidebar nav item's right-click menu: Open, then the item's one quick
 * action when it has one (New ticket, New Chat, Mark all as read).
 */
function SidebarNavMenu({
  label,
  selected = false,
  onOpen,
  action,
  children,
}: {
  label: string;
  selected?: boolean | undefined;
  onOpen: () => void;
  action?: SidebarNavAction;
  children: ReactElement;
}) {
  return (
    <ContextMenuTarget
      label={`${label} actions`}
      selected={selected}
      preload={preloadSidebarNavRows}
      menu={() => <LazySidebarNavRows onOpen={onOpen} action={action} />}
    >
      {children}
    </ContextMenuTarget>
  );
}

/** A secondary, trailing count; it is part of the row's name for assistive technology. */
function SidebarCount({ value }: { value: number }) {
  if (value === 0) return null;
  const exact = value.toLocaleString("en-US");
  const short = formatCount(value);
  return (
    <>
      {" "}
      <Tooltip content={exact} disabled={short === exact}>
        <span className="sidebar-count">
          {short === exact ? (
            <CrossfadeText>{short}</CrossfadeText>
          ) : (
            <>
              <span aria-hidden="true">
                <CrossfadeText>{short}</CrossfadeText>
              </span>
              <span className="sr-only">{exact}</span>
            </>
          )}
        </span>
      </Tooltip>
    </>
  );
}

/**
 * A group heading that is also the way to the page managing the group
 * (Projects, Plans): the nav row's hover and current fill on the 12px label,
 * with no change of padding (DESIGN.md section 6).
 */
function GroupHeading({
  label,
  current,
  onOpen,
  onWarm,
}: {
  label: string;
  current: boolean;
  onOpen: () => void;
  onWarm?: (() => void) | undefined;
}) {
  return (
    <div className="sidebar-heading">
      <button
        type="button"
        className="sidebar-heading-link"
        aria-current={current ? "page" : undefined}
        onClick={onOpen}
        onPointerEnter={onWarm}
        onFocus={onWarm}
      >
        {label}
      </button>
    </div>
  );
}

type GroupEntry = CollapsedGroupEntry;

function PlanSidebarButton({
  entry,
  descriptionId,
}: {
  entry: GroupEntry;
  descriptionId: string;
}) {
  return (
    <PlanRowMenu
      plan={{ id: entry.id, name: entry.name, archived: false }}
      selected={entry.active}
      onOpen={entry.onSelect}
    >
      <SidebarMenuButton
        isActive={entry.active}
        aria-label={entry.name}
        aria-describedby={entry.count ? descriptionId : undefined}
        onClick={entry.onSelect}
      >
        {entry.icon} <SidebarRecordLabel name={entry.name} />
        {entry.count && (
          <>
            <span className="sidebar-count" aria-hidden="true">
              {!!entry.reviewCount && <StatusDot tone="attention" size={6} />}
              {entry.count}
            </span>
            <span id={descriptionId} hidden>
              {entry.reviewCount ? entry.reviewCount + " in review · " : ""}
              {entry.count} completed
            </span>
          </>
        )}
      </SidebarMenuButton>
    </PlanRowMenu>
  );
}

/** The project glyph; dashed for "No project", the tickets that have none. */
const projectIcon = (unlinked = false) => (
  <DesktopIcon name={unlinked ? "FolderDashed" : "Folder"} />
);

export type View =
  | "tickets"
  | "projects"
  | "archived-projects"
  | "plans"
  | "archived-plans"
  | "settings"
  | "today"
  | "inbox"
  | "documents"
  | "artifacts"
  | "attachments"
  | "whiteboards"
  | "chats"
  | "agents"
  | "automations"
  | "workflow";
export const WorkspaceSidebar = memo(function WorkspaceSidebar({
  view: viewName,
  workspaceGraphOpen = false,
  onOpenPalette,
  createDisabledReason,
  counts,
  lists,
  projectRead,
  planRead,
  setView,
  projects,
  plans,
  scope,
  setCreating,
  createTriggerRef,
  navigation,
  onError,
  onProjectChange,
  onProjectCommitted,
  agentRoute = null,
  workflowProject = null,
  onOpenAgents,
  onPreloadView,
  chatSidebarFolded,
  onToggleChatSidebar,
  restoreScroll,
  rememberScroll,
  resolveReturnFocus,
}: {
  chatSidebarFolded?: boolean | undefined;
  onToggleChatSidebar?: () => void;
  restoreScroll?: (body: HTMLDivElement | null) => void;
  rememberScroll?: (position: number) => void;
  resolveReturnFocus?: (() => HTMLElement | null) | undefined;
  /** Preloads a sidebar destination's lazy view chunk on hover/focus. */
  onPreloadView?: ((view: View) => void) | undefined;
  /** The Agents page on screen, if Agents is. */
  agentRoute?: AgentRoute | null;
  /** The Project whose workflow page is open. */
  workflowProject?: string | null;
  onOpenAgents?: ((route: AgentRoute) => void) | undefined;
  navigation: {
    kind: "all" | "ready" | "progress" | "trash";
    project: string;
    plan: string;
  };
  view: View;
  /** The workspace graph covers the current view; only its entry is active. */
  workspaceGraphOpen?: boolean;
  onOpenPalette: (origin: HTMLButtonElement) => void;
  createDisabledReason: string | null;
  /** Work-view counts; Projects and Plans carry none (DESIGN.md section 6). */
  counts: SidebarCounts | null;
  lists: SidebarLists;
  projectRead: SidebarListRead;
  planRead: SidebarListRead;
  setView: (view: View) => void;
  projects: Project[];
  plans: { id: string; name: string; archived: boolean }[];
  scope: (
    next: "all" | "ready" | "progress" | "trash",
    project?: string,
    planId?: string,
  ) => void;
  setCreating: (value: boolean) => void;
  createTriggerRef: RefObject<HTMLElement | null>;
  /** Says a sidebar choice could not be saved; "" once one saves again. */
  onError: (message: string) => void;
  /** Refreshes Projects after one is edited or archived from its menu. */
  onProjectChange: () => Promise<void>;
  onProjectCommitted?: ((project: Project) => void) | undefined;
}) {
  // While the workspace graph is open no other entry reads as current.
  const view: View | null = workspaceGraphOpen ? null : viewName;
  // The close button and its Sheet must switch layouts together.
  const { isMobile, setOpenMobile } = useSidebar();
  const sidebarFolded = useSidebarFolded();
  // The sheet below 768px is never collapsed to icons.
  const collapsed = !isMobile && (chatSidebarFolded ?? sidebarFolded);
  const activePlanId =
    view === "tickets" && navigation.kind !== "trash" ? navigation.plan : "";
  const activeProjectId =
    view === "workflow"
      ? workflowProject
      : view === "tickets" && navigation.kind !== "trash" && !activePlanId
        ? navigation.project
        : null;
  const planProgress = usePlanProgress(plans).value;
  const attention = useInboxBadge();
  const { perform: performInbox } = useInboxAction(
    () => attention?.reload(),
    undefined,
    true,
  );
  const hasUnread = attention?.entries.some((entry) => !entry.read) ?? false;
  const markAllRead = () => {
    const ids =
      attention?.entries
        .filter((entry) => !entry.read)
        .map((entry) => entry.id) ?? [];
    if (!ids.length) return;
    void performInbox(
      "Marked Inbox entries read",
      async () => {
        for (let start = 0; start < ids.length; start += 100)
          await inboxClient.setRead(ids.slice(start, start + 100), true);
      },
      async () => {
        for (let start = 0; start < ids.length; start += 100)
          await inboxClient.setRead(ids.slice(start, start + 100), false);
      },
    );
  };
  // Many records changed on two computers wait as one group in the Inbox.
  const conflictGroup =
    (useSyncStatus().status?.needs_review?.length ?? 0) > GROUPED_CONFLICTS
      ? 1
      : 0;
  const needsCount = (attention?.needsCount ?? 0) + conflictGroup;
  const unread = (counts?.unread_inbox ?? 0) > 0;
  const inboxLabel = needsCount
    ? `Inbox, ${needsCount} ${needsCount === 1 ? "needs" : "need"} you`
    : unread
      ? `Inbox, ${counts?.unread_inbox} unread`
      : "Inbox";
  const chatOverview = useChatOverview();
  const { requestChat } = useChatRequests();
  // Chats shows what runs and what finished unseen. Chats waiting on the person
  // are counted once, in the Inbox.
  const unreadChats = chatOverview.unread;
  // Said politely whatever the view. The Chats count the host keeps (an
  // approval, a question or a failure) is the source, not the Inbox badge: the
  // badge also counts reminders and agent reviews, so it is not "Chats waiting".
  const waitingChats = chatOverview.needs_you;
  const working = chatOverview.working;
  const chatCounts = [
    working > 0 && `${working} working`,
    unreadChats > 0 && `${unreadChats} unread`,
  ].filter((part): part is string => Boolean(part));
  const chatsLabel = ["Chats", ...chatCounts].join(" · ");
  const chatsName = ["Chats", ...chatCounts].join(", ");
  const projectRows = orderSidebarList(
    lists.workspaceId ? projects.filter((project) => !project.archived) : [],
    lists.pins?.projects ?? [],
    lists.opened,
    lists.selectionForOrder("projects", activeProjectId),
  );
  const projectEntry = (project: Project): GroupEntry => ({
    id: project.id,
    name: project.name,
    active: activeProjectId === project.id,
    icon: projectIcon(),
    onSelect: () => scope("all", project.id),
  });
  const projectVisible = projectRows.visible.map(projectEntry);
  const projectHidden = projectRows.hidden.map(projectEntry);
  const unlinked: GroupEntry | null =
    lists.workspaceId &&
    (activeProjectId === "unlinked" || counts?.has_projectless_tickets)
      ? {
          id: "unlinked",
          name: "No project",
          active: activeProjectId === "unlinked",
          icon: projectIcon(true),
          onSelect: () => scope("all", "unlinked"),
        }
      : null;
  const projectsById = useMemo(
    () =>
      new Map(
        projects
          .filter((project) => !project.archived)
          .map((project) => [project.id, project]),
      ),
    [projects],
  );
  const withProjectMenu = (entry: GroupEntry, button: ReactElement) => {
    const project = projectsById.get(entry.id);
    return project ? (
      <ProjectSidebarMenu
        project={project}
        active={entry.active}
        onOpen={entry.onSelect}
        onChange={onProjectChange}
        onCommitted={onProjectCommitted}
        newTicketDisabledReason={createDisabledReason}
      >
        {button}
      </ProjectSidebarMenu>
    ) : (
      button
    );
  };
  const projectButton = (entry: GroupEntry) =>
    withProjectMenu(
      entry,
      <SidebarMenuButton isActive={entry.active} onClick={entry.onSelect}>
        {entry.icon} <SidebarRecordLabel name={entry.name} />
      </SidebarMenuButton>,
    );
  const planScopeDescription = useId();
  const planRows = orderSidebarList(
    lists.workspaceId ? plans.filter((plan) => !plan.archived) : [],
    lists.pins?.plans ?? [],
    lists.opened,
    lists.selectionForOrder("plans", activePlanId),
  );
  const planEntry = (plan: (typeof plans)[number]): GroupEntry => {
    const progress = planProgress(plan.id);
    return {
      id: plan.id,
      name: plan.name,
      active: activePlanId === plan.id,
      icon: progress ? (
        <PlanRing name={plan.name} counts={progress} decorative />
      ) : (
        <DesktopIcon name="Layers" />
      ),
      count: progress
        ? progress.done +
          "/" +
          (progress.todo +
            progress.in_progress +
            progress.in_review +
            progress.done)
        : "",
      reviewCount: progress?.in_review ?? 0,
      onSelect: () => scope("all", "all", plan.id),
    };
  };
  const planVisible = planRows.visible.map(planEntry);
  const planHidden = planRows.hidden.map(planEntry);
  const { setBody, more: moreBelow } = useMoreBelow();
  const attachBody = useCallback(
    (body: HTMLDivElement | null) => {
      setBody(body);
      restoreScroll?.(body);
    },
    [setBody, restoreScroll],
  );
  // Ended as Needs attention, and not yet run again, taken over or dismissed.
  const runsWaiting = counts?.runs_needing_you ?? 0;
  const automationsLabel =
    runsWaiting > 0
      ? `Automations, ${runsWaiting} ${runsWaiting === 1 ? "run needs" : "runs need"} you`
      : "Automations";
  const warm = (target: View) =>
    onPreloadView
      ? {
          onPointerEnter: () => onPreloadView(target),
          onFocus: () => onPreloadView(target),
        }
      : {};
  return (
    // The sidebar sits outside the content pane's status line; its menus
    // report on that pane's line.
    <StatusLineRegion host={mainPane}>
      <Sidebar
        collapsible={isMobile ? "offcanvas" : "none"}
        className="sidebar"
        data-responsive-navigation="navigation"
        data-collapsed={collapsed || undefined}
        data-more-below={moreBelow || undefined}
        closeOnAction
        resolveReturnFocus={resolveReturnFocus}
        mobileSheetDescription="Workspace views, projects, and Plans."
      >
        <SidebarHeader
          className="sidebar-header"
          data-responsive-navigation="navigation"
        >
          <div className="sidebar-top" data-tauri-drag-region>
            <strong className="sidebar-wordmark" data-tauri-drag-region>
              ticketd
              <span className="sidebar-wordmark-cursor" aria-hidden="true">
                _
              </span>
            </strong>
            {!isMobile && (
              <IconButton
                label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
                onClick={() => {
                  if (chatSidebarFolded !== undefined) {
                    onToggleChatSidebar?.();
                    return;
                  }
                  onError(
                    setPreference("sidebar", collapsed ? "open" : "folded")
                      ? ""
                      : "Couldn't save the sidebar state. This window can't store preferences right now.",
                  );
                }}
              >
                {collapsed ? (
                  <DesktopIcon name="PanelLeftOpen" />
                ) : (
                  <DesktopIcon name="PanelLeftClose" />
                )}
              </IconButton>
            )}
            <Tooltip
              content={createDisabledReason ?? "New ticket"}
              shortcut={shortcutLabel("new-ticket")}
            >
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label="New ticket"
                aria-disabled={!!createDisabledReason}
                aria-description={createDisabledReason ?? undefined}
                aria-keyshortcuts={ariaKeyShortcuts("new-ticket")}
                onClick={(event) => {
                  if (createDisabledReason) return;
                  createTriggerRef.current = event.currentTarget;
                  setCreating(true);
                }}
              >
                <DesktopIcon name="SquarePen" />
              </Button>
            </Tooltip>
            {isMobile && (
              <IconButton
                label="Close navigation"
                tooltipSide="bottom"
                onClick={() => setOpenMobile(false)}
              >
                <DesktopIcon name="X" />
              </IconButton>
            )}
          </div>
          <div className="sidebar-nav sidebar-jump">
            <Tooltip
              content="Search or jump to…"
              shortcut={shortcutLabel("command-palette")}
            >
              <SidebarMenuButton
                type="button"
                aria-label="Search or jump to…"
                data-responsive-navigation="search"
                aria-keyshortcuts={ariaKeyShortcuts("command-palette")}
                onClick={(event) => onOpenPalette(event.currentTarget)}
              >
                <DesktopIcon name="Search" />
                <span className="sidebar-label">Search or jump to…</span>
                <ButtonKeyHint>
                  {shortcutLabel("command-palette")}
                </ButtonKeyHint>
              </SidebarMenuButton>
            </Tooltip>
          </div>
        </SidebarHeader>
        <SidebarContent
          ref={attachBody}
          onScroll={(event) => {
            rememberScroll?.(event.currentTarget.scrollTop);
          }}
          className="sidebar-body"
          data-responsive-navigation="navigation"
        >
          <nav aria-label="Workspace views" className="sidebar-nav">
            <SidebarMenu>
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={view === "today"}
                  tooltip="Today"
                  aria-keyshortcuts={ariaKeyShortcuts("go-today")}
                  aria-label="Today"
                  onClick={() => setView("today")}
                >
                  <DesktopIcon name="Calendar" />
                  <span className="sidebar-label">Today</span>
                </SidebarMenuButton>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarNavMenu
                  label="Inbox"
                  selected={view === "inbox"}
                  onOpen={() => setView("inbox")}
                  action={{
                    label: "Mark all as read",
                    icon: <DesktopIcon name="CheckCheck" />,
                    run: markAllRead,
                    disabled: !hasUnread,
                    ...(!hasUnread && {
                      reason: "Nothing unread.",
                    }),
                  }}
                >
                  <SidebarMenuButton
                    isActive={view === "inbox"}
                    tooltip={inboxLabel}
                    aria-label={inboxLabel}
                    onClick={() => setView("inbox")}
                    {...warm("inbox")}
                  >
                    <DesktopIcon name="Inbox" />{" "}
                    <span className="sidebar-label">Inbox</span>
                    {(needsCount > 0 || unread) && (
                      <span className="sidebar-count" aria-hidden="true">
                        <StatusDot
                          tone={needsCount ? "attention" : "unread"}
                          size={6}
                        />
                        {needsCount > 0 && (
                          <CrossfadeText>{String(needsCount)}</CrossfadeText>
                        )}
                      </span>
                    )}
                  </SidebarMenuButton>
                </SidebarNavMenu>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarNavMenu
                  label="All tickets"
                  selected={
                    navigation.kind !== "trash" &&
                    navigation.project === "all" &&
                    !navigation.plan &&
                    view === "tickets"
                  }
                  onOpen={() => scope("all")}
                  action={{
                    label: "New ticket",
                    icon: <DesktopIcon name="SquarePen" />,
                    run: () => {
                      if (createDisabledReason) return;
                      createTriggerRef.current = null;
                      setCreating(true);
                    },
                    disabled: !!createDisabledReason,
                    ...(createDisabledReason && {
                      reason: createDisabledReason,
                    }),
                  }}
                >
                  <SidebarMenuButton
                    isActive={
                      navigation.kind !== "trash" &&
                      navigation.project === "all" &&
                      !navigation.plan &&
                      view === "tickets"
                    }
                    tooltip="All tickets"
                    onClick={() => scope("all")}
                  >
                    <DesktopIcon name="ListTodo" />{" "}
                    <span className="sidebar-label">All tickets</span>
                    {counts?.total !== undefined && (
                      <SidebarCount value={counts.total} />
                    )}
                  </SidebarMenuButton>
                </SidebarNavMenu>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarNavMenu
                  label="Chats"
                  selected={view === "chats"}
                  onOpen={() => setView("chats")}
                  action={{
                    label: "New Chat",
                    icon: <DesktopIcon name="MessageSquarePlus" />,
                    run: () => requestChat({ kind: "new" }),
                  }}
                >
                  <SidebarMenuButton
                    isActive={view === "chats"}
                    tooltip={chatsLabel}
                    aria-label={chatsName}
                    onClick={() => setView("chats")}
                    {...warm("chats")}
                  >
                    <DesktopIcon name="MessagesSquare" />{" "}
                    <span className="sidebar-label">Chats</span>
                    {(working > 0 || unreadChats > 0) && (
                      <span className="sidebar-count" aria-hidden="true">
                        {working > 0 && (
                          <span className="sidebar-working">
                            <Spinner size={16} />
                          </span>
                        )}
                        {working > 0 && <span>{working}</span>}
                        {unreadChats > 0 && (
                          <StatusDot tone="unread" size={6} />
                        )}
                      </span>
                    )}
                  </SidebarMenuButton>
                </SidebarNavMenu>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={view === "whiteboards"}
                  tooltip="Whiteboard"
                  onClick={() => setView("whiteboards")}
                  {...warm("whiteboards")}
                >
                  <DesktopIcon name="Whiteboard" />{" "}
                  <span className="sidebar-label">Whiteboard</span>
                </SidebarMenuButton>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={view === "automations"}
                  tooltip={automationsLabel}
                  aria-label={automationsLabel}
                  onClick={() => setView("automations")}
                  {...warm("automations")}
                >
                  <DesktopIcon name="Workflow" />{" "}
                  <span className="sidebar-label">Automations</span>
                  {runsWaiting > 0 && (
                    <span className="sidebar-count" aria-hidden="true">
                      <StatusDot tone="attention" size={6} />
                      <span>{runsWaiting}</span>
                    </span>
                  )}
                </SidebarMenuButton>
              </SidebarMenuItem>
            </SidebarMenu>
          </nav>
          <span role="status" className="sr-only">
            {unread ? "Unread inbox items" : ""}
          </span>
          <span role="status" className="sr-only">
            {runsWaiting > 0 ? automationsLabel : ""}
          </span>
          <span role="status" className="sr-only">
            {waitingChats > 0
              ? `${waitingChats} ${waitingChats === 1 ? "Chat" : "Chats"} waiting`
              : ""}
          </span>
          <div className="sidebar-scroll">
            {collapsed ? (
              <nav aria-label="Personal Agents" className="sidebar-nav">
                <SidebarMenu>
                  <SidebarMenuItem>
                    <SidebarMenuButton
                      isActive={view === "agents"}
                      tooltip="Personal Agents"
                      aria-label="Personal Agents"
                      onClick={() => setView("agents")}
                      {...warm("agents")}
                    >
                      <DesktopIcon name="Bot" />
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                </SidebarMenu>
              </nav>
            ) : (
              onOpenAgents && (
                <SidebarAgents
                  current={view === "agents" ? agentRoute : null}
                  active={view === "agents"}
                  onOpen={onOpenAgents}
                  onOpenDirectory={() => setView("agents")}
                  lists={lists}
                  onError={onError}
                />
              )
            )}
            <SidebarGroup
              className="sidebar-group"
              data-open={lists.revealed.has("projects") || undefined}
            >
              <FoldingGroup
                collapsed={collapsed}
                rail={
                  <nav aria-label="Projects" className="sidebar-nav">
                    <SidebarMenu>
                      <GroupMenu
                        label="Projects"
                        icon="Folder"
                        read={sidebarListRead(lists, projectRead)}
                        entries={[
                          ...projectVisible,
                          ...projectHidden,
                          ...(unlinked ? [unlinked] : []),
                        ]}
                        manage={{
                          label: "All projects",
                          current:
                            view === "projects" || view === "archived-projects",
                          onSelect: () => setView("projects"),
                        }}
                      />
                    </SidebarMenu>
                  </nav>
                }
              >
                <GroupHeading
                  label="Projects"
                  current={view === "projects" || view === "archived-projects"}
                  onOpen={() => setView("projects")}
                  onWarm={
                    onPreloadView ? () => onPreloadView("projects") : undefined
                  }
                />
                <SidebarList
                  kind="projects"
                  label="Project scopes"
                  visible={projectVisible}
                  hidden={projectHidden}
                  selected={activeProjectId}
                  lists={lists}
                  read={projectRead}
                  row={projectButton}
                  onError={onError}
                  extra={
                    unlinked && (
                      <SidebarMenuItem>
                        {projectButton(unlinked)}
                      </SidebarMenuItem>
                    )
                  }
                />
              </FoldingGroup>
            </SidebarGroup>
            <SidebarGroup
              className="sidebar-group"
              data-open={lists.revealed.has("plans") || undefined}
            >
              <FoldingGroup
                collapsed={collapsed}
                rail={
                  <nav aria-label="Plans" className="sidebar-nav">
                    <SidebarMenu>
                      <GroupMenu
                        label="Plans"
                        icon="Layers"
                        read={sidebarListRead(lists, planRead)}
                        entries={[...planVisible, ...planHidden]}
                        manage={{
                          label: "All Plans",
                          current:
                            view === "plans" || view === "archived-plans",
                          onSelect: () => setView("plans"),
                        }}
                      />
                    </SidebarMenu>
                  </nav>
                }
              >
                <GroupHeading
                  label="Plans"
                  current={view === "plans" || view === "archived-plans"}
                  onOpen={() => setView("plans")}
                  onWarm={
                    onPreloadView ? () => onPreloadView("plans") : undefined
                  }
                />
                <SidebarList
                  kind="plans"
                  label="Plan scopes"
                  visible={planVisible}
                  hidden={planHidden}
                  selected={activePlanId}
                  lists={lists}
                  read={planRead}
                  row={(entry) => (
                    <PlanSidebarButton
                      entry={entry}
                      descriptionId={planScopeDescription + "-" + entry.id}
                    />
                  )}
                  onError={onError}
                />
              </FoldingGroup>
            </SidebarGroup>
            <SidebarGroup className="sidebar-group">
              {!collapsed && <div className="sidebar-heading">Context</div>}
              <nav aria-label="Context" className="sidebar-nav">
                <SidebarMenu>
                  <SidebarMenuItem>
                    <SidebarMenuButton
                      isActive={view === "documents"}
                      tooltip="Documents"
                      onClick={() => setView("documents")}
                      {...warm("documents")}
                    >
                      <DesktopIcon name="FileText" />{" "}
                      <span className="sidebar-label">Documents</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                  <SidebarMenuItem>
                    <SidebarMenuButton
                      isActive={view === "artifacts"}
                      tooltip="Artifacts"
                      onClick={() => setView("artifacts")}
                      {...warm("artifacts")}
                    >
                      <DesktopIcon name="Box" />{" "}
                      <span className="sidebar-label">Artifacts</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                  <SidebarMenuItem>
                    <SidebarMenuButton
                      isActive={view === "attachments"}
                      tooltip="Files"
                      onClick={() => setView("attachments")}
                      {...warm("attachments")}
                    >
                      <DesktopIcon name="Files" />{" "}
                      <span className="sidebar-label">Files</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                </SidebarMenu>
              </nav>
            </SidebarGroup>
          </div>
        </SidebarContent>
        <SidebarFooter
          className="sidebar-footer"
          data-responsive-navigation="navigation"
        >
          <nav
            aria-label="Workspace controls"
            className="sidebar-footer-actions"
          >
            <SidebarSettingsButton
              current={view === "settings"}
              onClick={() => setView("settings")}
              onPreload={
                onPreloadView ? () => onPreloadView("settings") : undefined
              }
            />
            <IconButton
              label="Trash"
              shortcut={shortcutLabel("go-trash")}
              aria-keyshortcuts={ariaKeyShortcuts("go-trash")}
              aria-current={
                navigation.kind === "trash" && view === "tickets"
                  ? "page"
                  : undefined
              }
              onClick={() => scope("trash")}
            >
              <DesktopIcon name="Trash2" />
            </IconButton>
            <SidebarSyncStatus />
          </nav>
        </SidebarFooter>
      </Sidebar>
    </StatusLineRegion>
  );
});
