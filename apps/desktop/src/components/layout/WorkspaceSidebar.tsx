import { m } from "motion/react";
import { arrival, departure, rowTokens } from "@/components/ui/row-motion";
import { ArrivingGroup } from "./ArrivingGroup";
import { FoldingGroup } from "./FoldingGroup";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import {
  Inbox,
  CirclePlay,
  ListTodo,
  MessageSquarePlus,
  MessagesSquare,
  Bot,
  Workflow,
  Trash2,
  SquarePen,
  ArrowUpRight,
  CheckCheck,
  Folder,
  Layers,
  FileText,
  Paperclip,
  Network,
  PanelLeftClose,
  PanelLeftOpen,
  Rows3,
  Search,
  LoaderCircle,
  X,
} from "lucide-react";
import { plansClient, type PlanCounts } from "@/lib/api/plans";
import { StatusLineRegion } from "@/components/ui/status-line";
import { PlanRing } from "@/features/plans/PlanProgress";
import { PlanRowMenu } from "@/features/plans/PlanRowMenu";
import { ProjectSidebarMenu } from "@/features/projects/ProjectSidebarMenu";
import { useWorkspaceChange } from "@/lib/workspace-change";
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
import { CrossfadeText, Presence } from "@/components/ui/motion";
import { Tooltip } from "@/components/ui/tooltip";
import { IconButton } from "@/components/ui/icon-button";
import { SheetClose } from "@/components/ui/sheet";
import { StatusDot } from "@/components/ui/status-dot";
import type { Project } from "@/lib/api/client";
import type { SidebarCounts } from "@/lib/api/counts";
import {
  useContext,
  useEffect,
  useId,
  useState,
  type ComponentType,
  type ReactElement,
  type ReactNode,
  type RefObject,
} from "react";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import { setPreference, usePreferences } from "@/lib/preferences";
import { SidebarSettingsButton } from "@/components/layout/SidebarSettingsButton";
import { SidebarSyncStatus } from "@/features/sync-status/SidebarSyncStatus";
import { useChatFeature } from "@/features/chats/use-chats";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useMenuParts } from "@/components/ui/menu-parts";
import { inboxClient } from "@/lib/api/inbox";
import { useInboxAction } from "@/features/tickets/use-inbox-action";
import { Kbd } from "@/components/ui/kbd";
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
        <ArrowUpRight aria-hidden="true" />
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
  return (
    <>
      {" "}
      <span className="sidebar-count">
        <CrossfadeText>{String(value)}</CrossfadeText>
      </span>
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
}: {
  label: string;
  current: boolean;
  onOpen: () => void;
}) {
  return (
    <div className="sidebar-heading">
      <button
        type="button"
        className="sidebar-heading-link"
        aria-current={current ? "page" : undefined}
        onClick={onOpen}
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
  icon: Icon,
  entries,
  manage,
}: {
  label: string;
  icon: ComponentType<{ size?: number; "aria-hidden"?: boolean }>;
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
              <Icon size={16} aria-hidden />
            </SidebarMenuButton>
          </DropdownMenuTrigger>
        </Tooltip>
        <DropdownMenuContent side="right" align="start">
          <DropdownMenuLabel>{label}</DropdownMenuLabel>
          <DropdownMenuRadioGroup value={current?.key ?? ""}>
            {entries.map((entry) => (
              <DropdownMenuRadioItem
                key={entry.key}
                value={entry.key}
                onSelect={entry.onSelect}
              >
                {entry.icon}
                {entry.label}
              </DropdownMenuRadioItem>
            ))}
          </DropdownMenuRadioGroup>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={manage.onSelect}>
            <Rows3 aria-hidden />
            {manage.label}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </SidebarMenuItem>
  );
}

/** The project glyph; dashed for "No project", the tickets that have none. */
const projectIcon = (unlinked = false) => (
  <Folder
    size={16}
    aria-hidden="true"
    {...(unlinked && { style: { strokeDasharray: "2.5 2.5" } })}
  />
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
  | "attachments"
  | "chats"
  | "agents"
  | "automations";
export function WorkspaceSidebar({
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
}: {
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
  createTriggerRef: RefObject<HTMLButtonElement | null>;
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
  const { sidebarCollapsed } = usePreferences();
  // The sheet below 768px is never collapsed to icons.
  const collapsed = !isMobile && sidebarCollapsed;
  const openGraph = useContext(ContextGraphNavigation);
  const change = useWorkspaceChange();
  const [planProgress, setPlanProgress] = useState<Record<string, PlanCounts>>(
    {},
  );
  useEffect(() => {
    let live = true;
    void Promise.all(
      plans
        .filter((plan) => !plan.archived)
        .map(async (plan) => {
          try {
            return [
              plan.id,
              (await plansClient.show(plan.id, 0, 0, false)).counts,
            ] as const;
          } catch {
            return [plan.id, null] as const;
          }
        }),
    ).then((results) => {
      if (live)
        setPlanProgress((previous) =>
          Object.fromEntries(
            results.flatMap(([id, result]) => {
              const counts = result ?? previous[id];
              return counts ? [[id, counts]] : [];
            }),
          ),
        );
    });
    return () => {
      live = false;
    };
  }, [plans, change]);
  const attention = useInboxAttention();
  const { perform: performInbox } = useInboxAction(
    () => attention?.reload(),
    undefined,
    true,
  );
  const unreadEntries = attention?.entries.filter((entry) => !entry.read) ?? [];
  const markAllRead = () => {
    const ids = unreadEntries.map((entry) => entry.id);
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
  const needsCount = attention?.needsCount ?? 0;
  const unread = (counts?.unread_inbox ?? 0) > 0;
  const inboxLabel = needsCount
    ? `Inbox, ${needsCount} ${needsCount === 1 ? "needs" : "need"} you`
    : unread
      ? `Inbox, ${counts?.unread_inbox} unread`
      : "Inbox";
  const chat = useChatFeature();
  // Chats shows what runs and what finished unseen. Chats waiting on the person
  // are counted once, in the Inbox.
  const unreadChats = chat.overview.unread;
  // Said politely whatever the view. The Chats count the host keeps (an
  // approval, a question or a failure) is the source, not the Inbox badge: the
  // badge also counts reminders and agent reviews, so it is not "Chats waiting".
  const waitingChats = chat.overview.needs_you;
  const working = chat.overview.working;
  const chatCounts = [
    working > 0 && `${working} working`,
    unreadChats > 0 && `${unreadChats} unread`,
  ].filter((part): part is string => Boolean(part));
  const chatsLabel = ["Chats", ...chatCounts].join(" · ");
  const chatsName = ["Chats", ...chatCounts].join(", ");
  const projectRowTokens = rowTokens();
  const projectEntries: GroupEntry[] = [
    ...projects
      .filter((project) => !project.archived)
      .map((p) => ({
        key: p.id,
        label: p.name,
        active: navigation.project === p.id && view === "tickets",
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
  ];
  const withProjectMenu = (entry: GroupEntry, button: ReactElement) => {
    const project = projects.find(({ id }) => id === entry.key);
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
  const planEntries: GroupEntry[] = plans
    .filter((plan) => !plan.archived)
    .map((plan) => {
      const progress = planProgress[plan.id];
      return {
        key: plan.id,
        label: plan.name,
        active: navigation.plan === plan.id && view === "tickets",
        icon: progress ? (
          <PlanRing name={plan.name} counts={progress} decorative />
        ) : (
          <Layers size={16} aria-hidden="true" />
        ),
        count: progress
          ? `${progress.done}/${progress.todo + progress.in_progress + progress.in_review + progress.done}`
          : "",
        reviewCount: progress?.in_review ?? 0,
        onSelect: () => scope("all", "all", plan.id),
      };
    });
  // Ended as Needs attention, and not yet run again, taken over or dismissed.
  const runsWaiting = counts?.runs_needing_you ?? 0;
  const automationsLabel =
    runsWaiting > 0
      ? `Automations, ${runsWaiting} ${runsWaiting === 1 ? "run needs" : "runs need"} you`
      : "Automations";
  return (
    // The sidebar sits outside the content pane's status line; its menus
    // report on that pane's line.
    <StatusLineRegion host={mainPane}>
      <Sidebar
        collapsible={isMobile ? "offcanvas" : "none"}
        className="sidebar"
        data-responsive-navigation="navigation"
        data-collapsed={collapsed || undefined}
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
                    setPreference("sidebarCollapsed", !collapsed)
                      ? ""
                      : "Couldn't save the sidebar state. This window can't store preferences right now.",
                  )
                }
              >
                {collapsed ? (
                  <PanelLeftOpen aria-hidden="true" />
                ) : (
                  <PanelLeftClose aria-hidden="true" />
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
                <SquarePen aria-hidden="true" />
              </Button>
            </Tooltip>
            {isMobile && (
              <SheetClose asChild>
                <IconButton label="Close navigation" tooltipSide="bottom">
                  <X aria-hidden="true" />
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
                <Search aria-hidden="true" />
                <span className="sidebar-label">Search or jump to…</span>
                <Kbd aria-hidden="true">{shortcutLabel("command-palette")}</Kbd>
              </SidebarMenuButton>
            </Tooltip>
          </div>
        </SidebarHeader>
        <SidebarContent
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
                    icon: <CheckCheck aria-hidden="true" />,
                    run: markAllRead,
                    disabled: unreadEntries.length === 0,
                    ...(unreadEntries.length === 0 && {
                      reason: "Nothing unread.",
                    }),
                  }}
                >
                  <SidebarMenuButton
                    isActive={view === "inbox"}
                    tooltip={inboxLabel}
                    aria-label={inboxLabel}
                    onClick={() => setView("inbox")}
                  >
                    <Inbox size={16} />{" "}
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
                    icon: <SquarePen aria-hidden="true" />,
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
                    <ListTodo size={16} />{" "}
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
                  <CirclePlay size={16} />{" "}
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
                    icon: <MessageSquarePlus aria-hidden="true" />,
                    run: () => chat.requestChat({ kind: "new" }),
                  }}
                >
                  <SidebarMenuButton
                    isActive={view === "chats"}
                    tooltip={chatsLabel}
                    aria-label={chatsName}
                    onClick={() => setView("chats")}
                  >
                    <MessagesSquare size={16} />{" "}
                    <span className="sidebar-label">Chats</span>
                    {(working > 0 || unreadChats > 0) && (
                      <span className="sidebar-count" aria-hidden="true">
                        {working > 0 && (
                          <LoaderCircle
                            className="sidebar-working animate-spin"
                            aria-hidden="true"
                          />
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
                >
                  <Bot size={16} />{" "}
                  <span className="sidebar-label">Agents</span>
                </SidebarMenuButton>
              </SidebarMenuItem>
              <SidebarMenuItem>
                <SidebarMenuButton
                  isActive={view === "automations"}
                  tooltip={automationsLabel}
                  aria-label={automationsLabel}
                  onClick={() => setView("automations")}
                >
                  <Workflow size={16} />{" "}
                  <span className="sidebar-label">Automations</span>
                  {runsWaiting > 0 && (
                    <span className="sidebar-count" aria-hidden="true">
                      <StatusDot tone="attention" />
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
            <ArrivingGroup present={projects.length > 0 || hasTickets}>
              <SidebarGroup className="sidebar-group">
                <FoldingGroup
                  collapsed={collapsed}
                  rail={
                    <nav aria-label="Projects" className="sidebar-nav">
                      <SidebarMenu>
                        <GroupMenu
                          label="Projects"
                          icon={Folder}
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
                  />
                  <nav aria-label="Project scopes" className="sidebar-nav">
                    <SidebarMenu>
                      <Presence initial={false}>
                        {projectEntries.map((entry) => (
                          <ProjectSidebarItem
                            key={entry.key}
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
                    </SidebarMenu>
                  </nav>
                </FoldingGroup>
              </SidebarGroup>
            </ArrivingGroup>
            <ArrivingGroup present={plans.length > 0 || hasTickets}>
              <SidebarGroup className="sidebar-group">
                <FoldingGroup
                  collapsed={collapsed}
                  rail={
                    <nav aria-label="Plans" className="sidebar-nav">
                      <SidebarMenu>
                        <GroupMenu
                          label="Plans"
                          icon={Layers}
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
                  />
                  <nav aria-label="Plan scopes" className="sidebar-nav">
                    <SidebarMenu>
                      {planEntries.map((entry) => (
                        <SidebarMenuItem key={entry.key}>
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
                              aria-describedby={
                                entry.count
                                  ? `${planScopeDescription}-${entry.key}`
                                  : undefined
                              }
                              onClick={entry.onSelect}
                            >
                              {entry.icon}{" "}
                              <Tooltip content={entry.label} overflowOnly>
                                <span className="sidebar-label">
                                  {entry.label}
                                </span>
                              </Tooltip>
                              {entry.count && (
                                <>
                                  <span
                                    className="sidebar-count"
                                    aria-hidden="true"
                                  >
                                    {!!entry.reviewCount && (
                                      <StatusDot tone="attention" size={6} />
                                    )}
                                    {entry.count}
                                  </span>
                                  <span
                                    id={`${planScopeDescription}-${entry.key}`}
                                    hidden
                                  >
                                    {entry.reviewCount
                                      ? `${entry.reviewCount} in review · `
                                      : ""}
                                    {entry.count} completed
                                  </span>
                                </>
                              )}
                            </SidebarMenuButton>
                          </PlanRowMenu>
                        </SidebarMenuItem>
                      ))}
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
                    >
                      <FileText size={16} />{" "}
                      <span className="sidebar-label">Documents</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                  <SidebarMenuItem>
                    <SidebarMenuButton
                      isActive={view === "attachments"}
                      tooltip="Files"
                      onClick={() => setView("attachments")}
                    >
                      <Paperclip size={16} />{" "}
                      <span className="sidebar-label">Files</span>
                    </SidebarMenuButton>
                  </SidebarMenuItem>
                  {workspaceGraphEnabled && (
                    <SidebarMenuItem>
                      <SidebarMenuButton
                        isActive={workspaceGraphOpen}
                        tooltip="Workspace graph"
                        onClick={() => openGraph?.("__workspace__")}
                      >
                        <Network size={16} />{" "}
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
              <Trash2 aria-hidden="true" />
            </IconButton>
            <SidebarSyncStatus />
          </nav>
        </SidebarFooter>
      </Sidebar>
    </StatusLineRegion>
  );
}
