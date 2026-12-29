import { Spinner } from "@/components/ui/spinner";
import { m } from "motion/react";
import { arrival, departure, rowTokens } from "@/components/ui/row-motion";
import { ArrivingGroup } from "./ArrivingGroup";
import { FoldingGroup } from "./FoldingGroup";
import { useFoldedRows, useMoreBelow, useRecentFirst } from "./use-folded-rows";
import { useInboxBadge } from "@/features/tickets/use-inbox-attention";
import { GROUPED_CONFLICTS, useSyncStatus } from "@/features/sync/sync-status";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { useVisited } from "@/hooks/use-visited";
import { usePlanProgress } from "@/features/plans/plan-reads";
import { StatusLineRegion } from "@/components/ui/status-line";
import { PlanRing } from "@/features/plans/PlanProgress";
import { PlanRowMenu } from "@/features/plans/PlanRowMenu";
import { ProjectSidebarMenu } from "@/features/projects/ProjectSidebarMenu";
import { StatusIcon } from "@/features/tickets/StatusIcon";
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
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { formatCount } from "@/lib/format";
import { CrossfadeText, Presence } from "@/components/ui/motion";
import { Tooltip } from "@/components/ui/tooltip";
import { IconButton } from "@/components/ui/icon-button";
import { SheetClose } from "@/components/ui/sheet";
import { StatusDot } from "@/components/ui/status-dot";
import type { Project } from "@/lib/api/client";
import type { SidebarCounts } from "@/lib/api/counts";
import {
  cloneElement,
  isValidElement,
  memo,
  useContext,
  useId,
  useMemo,
  type ReactElement,
  type ReactNode,
  type RefObject,
} from "react";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import { setPreference, useSidebarFolded } from "@/lib/preferences";
import { SidebarSettingsButton } from "@/components/layout/SidebarSettingsButton";
import { SidebarSyncStatus } from "@/features/sync-status/SidebarSyncStatus";
import {
  useChatOverview,
  useChatRequests,
} from "@/features/chats/chat-contexts";
import { SidebarAgents } from "@/features/agents/SidebarAgents";
import type { AgentRoute } from "@/features/agents/route";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { inboxClient } from "@/lib/api/inbox";
import { useInboxAction } from "@/features/tickets/use-inbox-action";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";

const ProjectSidebarItem = m.create(SidebarMenuItem);

/** The content pane, where the status line posts for the whole window. */
const mainPane = {
  get current() {
    return document.getElementById("main-content");
  },
  set current(_element: HTMLElement | null) {},
};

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
  action?: {
    label: string;
    icon: ReactNode;
    run: () => void;
    disabled?: boolean;
    reason?: string;
  };
  children: ReactElement;
}) {
  return (
    <ContextMenuTarget
      label={`${label} actions`}
      selected={selected}
      menu={() => <SidebarNavRows onOpen={onOpen} action={action} />}
    >
      {children}
    </ContextMenuTarget>
  );
}

function SidebarNavRows({
  onOpen,
  action,
}: {
  onOpen: () => void;
  action: Parameters<typeof SidebarNavMenu>[0]["action"];
}) {
  const { Item, Shortcut } = useMenuParts();
  return (
    <>
      <Item onSelect={onOpen}>
        <DesktopIcon name="ArrowUpRight" />
        Open
        <Shortcut>↵</Shortcut>
      </Item>
      {action && (
        <Item
          disabled={action.disabled ?? false}
          {...(action.reason && { reason: action.reason })}
          onSelect={action.run}
        >
          {action.icon}
          {action.label}
        </Item>
      )}
    </>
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

type GroupEntry = {
  key: string;
  label: string;
  active: boolean;
  /** The entry's own icon, as on its expanded row. */
  icon: ReactNode;
  onSelect: () => void;
  count?: string;
  reviewCount?: number;
};

/**
 * A group on the folded rail: one icon that opens a menu of the group's
 * entries, so the rail holds a few fixed destinations and never scrolls. The
 * menu is headed by the group's name, gives each entry its row's icon, marks
 * the current one with a check, and ends with the group's page.
 */
function GroupMenu({
  label,
  icon,
  entries,
  manage,
}: {
  label: string;
  icon: DesktopIconName;
  entries: GroupEntry[];
  manage: { label: string; current: boolean; onSelect: () => void };
}) {
  const current = entries.find((entry) => entry.active);
  const name = current ? `${label}, ${current.label}` : label;
  return (
    <SidebarMenuItem>
      <DropdownMenu>
        <Tooltip content={name} side="right">
          <DropdownMenuTrigger asChild>
            <SidebarMenuButton
              isActive={!!current || manage.current}
              aria-label={name}
            >
              <DesktopIcon name={icon} />
            </SidebarMenuButton>
          </DropdownMenuTrigger>
        </Tooltip>
        <DropdownMenuContent
          side="right"
          align="start"
          data-menu="sidebar-group"
        >
          <DropdownMenuLabel>{label}</DropdownMenuLabel>
          <DropdownMenuRadioGroup value={current?.key ?? ""}>
            {entries.map((entry) => (
              <DropdownMenuRadioItem
                key={entry.key}
                value={entry.key}
                onSelect={entry.onSelect}
              >
                {/* A menu row draws its icon at 14px; the row's is 16px. */}
                {isValidElement<{ size: number }>(entry.icon) &&
                entry.icon.type === DesktopIcon
                  ? cloneElement(entry.icon, { size: 14 })
                  : entry.icon}
                {entry.label}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={manage.onSelect}>
            <DesktopIcon name="Rows3" size={14} />
            {manage.label}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </SidebarMenuItem>
  );
}

/** Keep visited rows alive so a resize or reorder cannot discard an open Plan dialog. */
function PlanSidebarItem({
  entry,
  hidden,
  descriptionId,
}: {
  entry: GroupEntry;
  hidden: boolean;
  descriptionId: string;
}) {
  const visited = useVisited(!hidden);
  if (!visited) return null;
  return (
    <SidebarMenuItem hidden={hidden}>
      <PlanRowMenu
        plan={{
          id: entry.key,
          name: entry.label,
          archived: false,
        }}
        selected={entry.active}
        onOpen={entry.onSelect}
      >
        <SidebarMenuButton
          isActive={entry.active}
          aria-label={entry.label}
          aria-describedby={entry.count ? descriptionId : undefined}
          onClick={entry.onSelect}
        >
          {entry.icon}{" "}
          <Tooltip content={entry.label} overflowOnly>
            <span className="sidebar-label">{entry.label}</span>
          </Tooltip>
          {entry.count && (
            <>
              <span className="sidebar-count" aria-hidden="true">
                {!!entry.reviewCount && <StatusDot tone="attention" size={6} />}
                {entry.count}
              </span>
              <span id={descriptionId} hidden>
                {entry.reviewCount ? `${entry.reviewCount} in review · ` : ""}
                {entry.count} completed
              </span>
            </>
          )}
        </SidebarMenuButton>
      </PlanRowMenu>
    </SidebarMenuItem>
  );
}

/** "Show 22 more" at the end of a long group; "Show fewer" once it is open. */
function MoreRow({
  open,
  hidden,
  waiting,
  onToggle,
}: {
  open: boolean;
  hidden: number;
  /** Hidden Plans with work to review. */
  waiting: number;
  onToggle: () => void;
}) {
  const label = open ? "Show fewer" : `Show ${hidden} more`;
  return (
    <li
      className="sidebar-more group/menu-item relative"
      data-slot="sidebar-menu-item"
      data-key={label + waiting}
    >
      <SidebarMenuButton
        aria-expanded={open}
        data-sidebar-dismiss="false"
        onClick={onToggle}
      >
        <DesktopIcon name={open ? "ChevronUp" : "ChevronDown"} />{" "}
        <span className="sidebar-label">{label}</span>
        {!open && waiting > 0 && (
          <>
            <Tooltip content={`${waiting} of these Plans have work to review`}>
              <span className="sidebar-count" aria-hidden="true">
                <StatusDot tone="attention" size={6} />
                {waiting}
              </span>
            </Tooltip>
            <span className="sr-only">, {waiting} with work to review</span>
          </>
        )}
      </SidebarMenuButton>
    </li>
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
  hasTickets,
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
}: {
  /** Preloads a sidebar destination's lazy view chunk on hover/focus. */
  onPreloadView?:
    | ((view: View, graphOrigin?: string | null) => void)
    | undefined;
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
  hasTickets: boolean;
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
  const { isMobile } = useSidebar();
  const sidebarFolded = useSidebarFolded();
  // The sheet below 768px is never collapsed to icons.
  const collapsed = !isMobile && sidebarFolded;
  const openGraph = useContext(ContextGraphNavigation);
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
  const projectRowTokens = rowTokens();
  const recentFirst = useRecentFirst();
  const projectsById = useMemo(
    () => new Map(projects.map((project) => [project.id, project])),
    [projects],
  );
  const projectEntries = useMemo<GroupEntry[]>(
    () => [
      ...recentFirst(projects)
        .filter((project) => !project.archived)
        .map((p) => ({
          key: p.id,
          label: p.name,
          active:
            (navigation.project === p.id && view === "tickets") ||
            workflowProject === p.id,
          icon: projectIcon(),
          onSelect: () => scope("all", p.id),
        })),
      {
        key: "unlinked",
        label: "No project",
        active: navigation.project === "unlinked" && view === "tickets",
        icon: projectIcon(true),
        onSelect: () => scope("all", "unlinked"),
      },
    ],
    [projects, recentFirst, navigation.project, view, workflowProject, scope],
  );
  const withProjectMenu = (entry: GroupEntry, button: ReactElement) => {
    const project = projectsById.get(entry.key);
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
  const planScopeDescription = useId();
  const planEntries = useMemo<GroupEntry[]>(
    () =>
      recentFirst(plans)
        .filter((plan) => !plan.archived)
        .map((plan) => {
          const progress = planProgress(plan.id);
          return {
            key: plan.id,
            label: plan.name,
            active: navigation.plan === plan.id && view === "tickets",
            icon: progress ? (
              <PlanRing name={plan.name} counts={progress} decorative />
            ) : (
              <DesktopIcon name="Layers" />
            ),
            count: progress
              ? `${progress.done}/${progress.todo + progress.in_progress + progress.in_review + progress.done}`
              : "",
            reviewCount: progress?.in_review ?? 0,
            onSelect: () => scope("all", "all", plan.id),
          };
        }),
    [plans, recentFirst, planProgress, navigation.plan, view, scope],
  );
  const { setBody, more: moreBelow } = useMoreBelow();
  const projectFold = useFoldedRows("projects");
  const planFold = useFoldedRows("plans");
  // "No project" goes with the hidden rows of a long list.
  const listed = projectEntries.length - 1;
  const projectsLong = listed > projectFold.limit;
  // One more row is shown: "Show 1 more" would take the same line.
  const planLong = planEntries.length > planFold.limit + 1;
  const projectHidden = (entry: GroupEntry, index: number) =>
    projectsLong &&
    !projectFold.open &&
    !entry.active &&
    (index >= projectFold.limit || entry.key === "unlinked");
  const planHidden = (entry: GroupEntry, index: number) =>
    planLong && !planFold.open && !entry.active && index >= planFold.limit;
  const hiddenPlans = planEntries.filter(planHidden);
  // Ended as Needs attention, and not yet run again, taken over or dismissed.
  const runsWaiting = counts?.runs_needing_you ?? 0;
  const automationsLabel =
    runsWaiting > 0
      ? `Automations, ${runsWaiting} ${runsWaiting === 1 ? "run needs" : "runs need"} you`
      : "Automations";
  const warm = (target: View, graphOrigin?: string | null) =>
    onPreloadView
      ? {
          onPointerEnter: () => onPreloadView(target, graphOrigin),
          onFocus: () => onPreloadView(target, graphOrigin),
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
                onClick={() =>
                  onError(
                    setPreference("sidebar", collapsed ? "open" : "folded")
                      ? ""
                      : "Couldn't save the sidebar state. This window can't store preferences right now.",
                  )
                }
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
              <SheetClose asChild>
                <IconButton label="Close navigation" tooltipSide="bottom">
                  <DesktopIcon name="X" />
                </IconButton>
              </SheetClose>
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
          ref={setBody}
          className="sidebar-body"
          data-responsive-navigation="navigation"
        >
          <nav aria-label="Workspace views" className="sidebar-nav">
            <SidebarMenu>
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
                    navigation.kind === "all" &&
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
                      navigation.kind === "all" &&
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
                <SidebarMenuButton
                  isActive={navigation.kind === "ready" && view === "tickets"}
                  tooltip="Ready"
                  onClick={() => scope("ready")}
                >
                  <DesktopIcon name="CirclePlay" />{" "}
                  <span className="sidebar-label">Ready</span>
                  {counts && <SidebarCount value={counts.ready} />}
                </SidebarMenuButton>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={
                    navigation.kind === "progress" && view === "tickets"
                  }
                  tooltip="In progress"
                  onClick={() => scope("progress")}
                >
                  <StatusIcon status="In progress" decorative />{" "}
                  <span className="sidebar-label">In progress</span>
                  {counts && <SidebarCount value={counts.in_progress} />}
                </SidebarMenuButton>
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
                  isActive={view === "agents"}
                  tooltip="Agents"
                  onClick={() => setView("agents")}
                  {...warm("agents")}
                >
                  <DesktopIcon name="Bot" />{" "}
                  <span className="sidebar-label">Agents</span>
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
            {!collapsed && onOpenAgents && (
              <SidebarAgents
                current={agentRoute}
                onOpen={onOpenAgents}
                onOpenDirectory={() => setView("agents")}
              />
            )}
            <ArrivingGroup present={projects.length > 0 || hasTickets}>
              <SidebarGroup
                className="sidebar-group"
                data-open={(projectsLong && projectFold.open) || undefined}
              >
                <FoldingGroup
                  collapsed={collapsed}
                  rail={
                    <nav aria-label="Projects" className="sidebar-nav">
                      <SidebarMenu>
                        <GroupMenu
                          label="Projects"
                          icon="Folder"
                          entries={projectEntries}
                          manage={{
                            label: "All projects",
                            current:
                              view === "projects" ||
                              view === "archived-projects",
                            onSelect: () => setView("projects"),
                          }}
                        />
                      </SidebarMenu>
                    </nav>
                  }
                >
                  <GroupHeading
                    label="Projects"
                    current={
                      view === "projects" || view === "archived-projects"
                    }
                    onOpen={() => setView("projects")}
                    onWarm={
                      onPreloadView
                        ? () => onPreloadView("projects")
                        : undefined
                    }
                  />
                  <nav aria-label="Project scopes" className="sidebar-nav">
                    <SidebarMenu>
                      <Presence initial={false}>
                        {projectEntries.map((entry, index) => (
                          <ProjectSidebarItem
                            key={entry.key}
                            hidden={projectHidden(entry, index)}
                            {...arrival(0, { space: true }, projectRowTokens)}
                            {...departure({ space: true }, projectRowTokens)}
                          >
                            {withProjectMenu(
                              entry,
                              <SidebarMenuButton
                                isActive={entry.active}
                                onClick={entry.onSelect}
                              >
                                {entry.icon}{" "}
                                <Tooltip content={entry.label} overflowOnly>
                                  <span className="sidebar-label">
                                    {entry.label}
                                  </span>
                                </Tooltip>
                              </SidebarMenuButton>,
                            )}
                          </ProjectSidebarItem>
                        ))}
                      </Presence>
                      {projectsLong && (
                        <MoreRow
                          open={projectFold.open}
                          hidden={projectEntries.filter(projectHidden).length}
                          waiting={0}
                          onToggle={projectFold.toggle}
                        />
                      )}
                    </SidebarMenu>
                  </nav>
                </FoldingGroup>
              </SidebarGroup>
            </ArrivingGroup>
            <ArrivingGroup present={plans.length > 0 || hasTickets}>
              <SidebarGroup
                className="sidebar-group"
                data-open={(planLong && planFold.open) || undefined}
              >
                <FoldingGroup
                  collapsed={collapsed}
                  rail={
                    <nav aria-label="Plans" className="sidebar-nav">
                      <SidebarMenu>
                        <GroupMenu
                          label="Plans"
                          icon="Layers"
                          entries={planEntries}
                          manage={{
                            label: "All Plans",
                            current: view === "plans",
                            onSelect: () => setView("plans"),
                          }}
                        />
                      </SidebarMenu>
                    </nav>
                  }
                >
                  <GroupHeading
                    label="Plans"
                    current={view === "plans"}
                    onOpen={() => setView("plans")}
                    onWarm={
                      onPreloadView ? () => onPreloadView("plans") : undefined
                    }
                  />
                  <nav aria-label="Plan scopes" className="sidebar-nav">
                    <SidebarMenu>
                      {planEntries.map((entry, index) => (
                        <PlanSidebarItem
                          key={entry.key}
                          entry={entry}
                          hidden={planHidden(entry, index)}
                          descriptionId={`${planScopeDescription}-${entry.key}`}
                        />
                      ))}
                      {planLong && (
                        <MoreRow
                          open={planFold.open}
                          hidden={hiddenPlans.length}
                          waiting={
                            hiddenPlans.filter((entry) => entry.reviewCount)
                              .length
                          }
                          onToggle={planFold.toggle}
                        />
                      )}
                    </SidebarMenu>
                  </nav>
                </FoldingGroup>
              </SidebarGroup>
            </ArrivingGroup>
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
                      isActive={view === "whiteboards"}
                      tooltip="Whiteboards"
                      onClick={() => setView("whiteboards")}
                      {...warm("whiteboards")}
                    >
                      <DesktopIcon name="Whiteboard" />{" "}
                      <span className="sidebar-label">Whiteboards</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                  {workspaceGraphEnabled && (
                    <SidebarMenuItem>
                      <SidebarMenuButton
                        isActive={workspaceGraphOpen}
                        tooltip="Workspace graph"
                        onClick={() => openGraph?.("__workspace__")}
                        {...warm("tickets", "__workspace__")}
                      >
                        <DesktopIcon name="Network" />{" "}
                        <span className="sidebar-label">Workspace graph</span>
                      </SidebarMenuButton>
                    </SidebarMenuItem>
                  )}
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
