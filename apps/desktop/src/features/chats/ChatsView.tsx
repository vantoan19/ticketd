import { useSteady } from "@/lib/steady";
import "@/features/chats/chat-shell.css";
import "@/features/chats/ticket-chats.css";
import "@/features/chats/chats.css";
import { Item } from "@/components/ui/item";
import { EmptyState } from "@/components/ui/empty-state";
import { emptyCopy } from "@/lib/empty-copy-views";
import {
  Fragment,
  memo,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { m } from "motion/react";
import { usePanelRef } from "react-resizable-panels";
import { glide } from "@/components/ui/row-motion";
import {
  Activity,
  Archive,
  ArrowLeft,
  BellOff,
  MessagesSquare,
  Trash2,
  Search,
  PanelLeftClose,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Reference } from "@/components/ui/reference";
import {
  AllTicketsNavigation,
  BesideTicket,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { DiscussionCrumb } from "@/features/discussions/DiscussionCrumb";
import { useDiscussionReturn } from "@/features/discussions/use-discussion-return";
import { AgentSourceQuote } from "@/features/chats/AgentSourceQuote";
import { useDiscussionSource } from "@/features/discussions/use-discussion-source";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import type { Plan } from "@/lib/api/plans";
import type { Project } from "@/lib/api/client";
import type { ChatStart } from "@/features/chats/ticket-chat";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import { chatFailure, type ChatFailureNotice } from "@/features/chats/failure";
import { Count } from "@/components/ui/count";
import { Skeleton } from "@/components/ui/skeleton";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import { NavigatorSearch } from "@/components/ui/navigator";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/components/ui/segmented-control";
import {
  ResizableHandle,
  ResizablePanel,
  ResizablePanelGroup,
} from "@/components/ui/resizable";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import { useNowSelector } from "@/lib/use-now";
import {
  useChatClient,
  type ChatSummary,
  type Retention,
} from "@/features/chats/client";
import { useTakenOverLine } from "@/features/automations/use-taken-over-line";
import { ChatDetail, type ViewTarget } from "@/features/chats/ChatDetail";
import { ChatActionRows, ChatMoreMenu } from "@/features/chats/ChatActionsMenu";
import { useChatActions } from "@/features/chats/use-chat-actions";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { LinkPicker } from "@/features/chats/LinkPicker";
import { Tooltip } from "@/components/ui/tooltip";
import { tasksWords } from "@/features/chats/background-tasks";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { RowTitle } from "@/features/chats/RowTitle";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  chatTime,
  emphasised,
  isLive,
  needsYou,
  rowStatus,
} from "@/features/chats/model";
import { NewChat } from "@/features/chats/NewChat";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { useAgentRecords } from "@/features/chats/use-agent-records";
import { useAgentFilter } from "@/features/agents/use-agent-filter";
import { useChatRequests, useChatList } from "@/features/chats/use-chats";
import { useStatusLine } from "@/components/ui/use-status-line";
import { NewDesignPane } from "@/features/artifacts/new-design/NewDesignPane";
import {
  MIN_NEW_DESIGN_CHAT_WIDTH,
  newDesignTarget,
  NOTHING_MADE,
} from "@/features/artifacts/new-design/new-design-tab";
import { useOptionalMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import { MIN_TABS_PANEL_WIDTH } from "@/features/tabs/tabs-storage";
import { useContainerWidth } from "@/features/tabs/use-container-width";

/** The title names the scope once and is its menu's trigger (CH-04). */
const SCOPES: { id: Retention; title: string }[] = [
  { id: "active", title: "Chats" },
  { id: "archived", title: "Archived Chats" },
  { id: "trashed", title: "Chats in Trash" },
];
/** The empty list per scope; New Chat is already in the header (P9). */
const EMPTY = {
  active: "chats",
  archived: "chats-archived",
  trashed: "chats-trash",
} as const;
/** Below 780px the Chat workspace stacks to a single pane with a ReturnCrumb. */
const STACK_MIN_WIDTH = 780;
const CHAT_LIST_DEFAULT_WIDTH = 272;
/** The Chat's 480px plus the ticket's 520px: below this the ticket replaces the Chat. */
const BESIDE_MIN_WIDTH = 1000;
const PANEL_STYLE = {
  display: "flex",
  flexDirection: "column",
  overflow: "hidden",
} as const;
type ChatFilter = "all" | "needs_you" | "active" | "unread";
const TRIAGE_GROUPS = ["Pinned", "Needs you", "Working", "Settled"] as const;
const FILTER_OPTIONS: SegmentedOption<ChatFilter>[] = [
  { value: "all", label: "All" },
  { value: "needs_you", label: "Needs you" },
  { value: "active", label: "Active" },
  { value: "unread", label: "Unread" },
];

function matchesChat(chat: ChatSummary, query: string, filter: ChatFilter) {
  if (chat.sub_agent) return false;
  if (
    (filter === "needs_you" && !needsYou(chat.status)) ||
    (filter === "active" &&
      !isLive(chat) &&
      chat.status.rank !== "monitoring") ||
    (filter === "unread" && !chat.status.unseen)
  )
    return false;
  return [
    chat.title,
    chat.project?.title,
    chat.first_ticket,
    ...chat.tickets.map((ticket) => ticket.reference),
  ].some((text) => text?.toLowerCase().includes(query));
}

/** Inside a group: waits for you, working, monitoring, then the rest. */
function rowTier(chat: ChatSummary) {
  if (needsYou(chat.status)) return 0;
  if (isLive(chat)) return 1;
  return chat.status.rank === "monitoring" ? 2 : 3;
}

/** The open Chat's row as it stood while it still waited for the person. */
type HeldRow = { id: string; view: string; tier: number; at: string };

/**
 * Monitors and long-running tasks keep running beside a Done or Idle Chat: a
 * quiet count, never a status word, since they hold nothing.
 */
function QuietTasks({ chat }: { chat: ChatSummary }) {
  const n = chat.quiet_tasks ?? 0;
  if (n === 0 || (chat.status.rank !== "done" && chat.status.rank !== "idle"))
    return null;
  return (
    <Tooltip
      content={`${tasksWords(n)} running. ${n === 1 ? "It doesn't" : "They don't"} hold Done.`}
    >
      <span className="chat-row-quiet">
        <Activity size={12} aria-hidden="true" />
        <span aria-hidden="true">{n}</span>
        <span className="sr-only">{`, ${tasksWords(n)} running`}</span>
      </span>
    </Tooltip>
  );
}

/**
 * Line two's one context item: the first linked ticket's status icon and
 * reference, with "+N" for the rest, else the Project. It gives way first.
 */
function RowContext({ chat }: { chat: ChatSummary }) {
  const [ticket, ...more] = chat.tickets;
  if (ticket)
    return (
      <span className="chat-row-context">
        <StatusIcon
          status={ticket.status}
          own={ticket.project_status}
          size={12}
        />
        <Reference>{ticket.reference}</Reference>
        {ticket.project_status && (
          <span className="chat-row-context-name" aria-hidden="true">
            {ticket.project_status.name}
          </span>
        )}
        {more.length > 0 && <span>+{more.length}</span>}
      </span>
    );
  if (chat.project)
    return (
      <span className="chat-row-context">
        <ProjectIcon project={chat.project} />
        <span className="chat-row-context-name">{chat.project.title}</span>
      </span>
    );
  return null;
}

/**
 * MOTION-14: the list is one Tab stop. Up and Down move between rows, Home and
 * End to the ends, Right Arrow to the row's actions and Left back to the row.
 */
function moveInList(event: React.KeyboardEvent<HTMLElement>) {
  const from = event.target as HTMLElement;
  const list = from.closest(".chat-rows");
  if (!list) return;
  const rows = Array.from(list.querySelectorAll<HTMLElement>(".chat-row"));
  const row = from
    .closest(".chat-row-item")
    ?.querySelector<HTMLElement>(".chat-row");
  const at = row ? rows.indexOf(row) : -1;
  const go = (index: number) => {
    event.preventDefault();
    rows[Math.max(0, Math.min(rows.length - 1, index))]?.focus();
  };
  if (event.key === "ArrowDown") go(at + 1);
  else if (event.key === "ArrowUp") go(at - 1);
  else if (event.key === "Home") go(0);
  else if (event.key === "End") go(rows.length - 1);
  else if (event.key === "ArrowRight" && from === row) {
    event.preventDefault();
    from
      .closest(".chat-row-item")
      ?.querySelector<HTMLElement>(".chat-row-more button")
      ?.focus();
  } else if (event.key === "ArrowLeft" && from !== row) {
    event.preventDefault();
    row?.focus();
  }
}

const rowFocusTarget = (anchor: HTMLElement) =>
  anchor.querySelector<HTMLButtonElement>(".chat-row");

/** An agent's step changes its own Chat's row; the others are kept. */
const CHAT_WORK_INTERVAL_MS = 15_000;

const ChatRow = memo(function ChatRow({
  chat,
  identity,
  active,
  tabStop,
  order,
  onOpen,
  onResult,
  query,
}: {
  chat: ChatSummary;
  identity: Agent | undefined;
  active: boolean;
  /** The row the list's one Tab stop lands on. */
  tabStop: boolean;
  /** Rows are measured for a glide only when the list's layout changes. */
  order: string;
  onOpen: (id: string) => void;
  query: string;
  onResult: (failure: ChatFailureNotice | null) => void;
}) {
  const timeText = useNowSelector((now) => chatTime(chat.updated_at, now));
  const limitStatus = useNowSelector((now) => {
    const resets = chat.limit_resets_at;
    if (
      resets == null ||
      (chat.status.rank !== "failed" && chat.status.rank !== "idle")
    ) {
      return null;
    }
    return resets * 1000 > now ? rowStatus(chat, now).word : null;
  });
  const [currentWork, setCurrentWork] = useState(chat.current_step);
  const workChangedAt = useRef<number | null>(null);
  useEffect(() => {
    const latest = chat.current_step;
    if (latest === currentWork) {
      workChangedAt.current ??= performance.now();
      return;
    }
    const elapsed = performance.now() - (workChangedAt.current ?? 0);
    const timer = setTimeout(
      () => {
        workChangedAt.current = performance.now();
        setCurrentWork(latest);
      },
      Math.max(0, CHAT_WORK_INTERVAL_MS - elapsed),
    );
    return () => clearTimeout(timer);
  }, [chat.current_step, currentWork]);
  const displayStatus = useMemo(
    () =>
      limitStatus !== null
        ? { ...chat.status, word: limitStatus, detail: null }
        : rowStatus(
            { ...chat, current_step: currentWork },
            Number.POSITIVE_INFINITY,
          ),
    [chat, currentWork, limitStatus],
  );
  const row = useRef<HTMLButtonElement>(null);
  const open = () => onOpen(chat.id);
  const [menu, setMenu] = useState(false);
  const [linking, setLinking] = useState(false);
  const client = useChatClient();
  const actions = useChatActions({
    chat: { ...chat, unseen: chat.status.unseen },
    onResult,
    onLink: () => setLinking(true),
    returnFocus: row,
  });
  const strong = emphasised(chat.status);
  const settled = rowTier(chat) === 3 && !chat.status.unseen;
  const result = [
    chat.title,
    displayStatus.word,
    displayStatus.detail,
    chat.tickets[0]?.reference ?? chat.first_ticket ?? chat.project?.title,
  ]
    .filter(Boolean)
    .join(" · ");
  const more = useRef<HTMLSpanElement>(null);
  // The actions are reached with Right Arrow, not Tab.
  useLayoutEffect(() => {
    more.current?.querySelector("button")?.setAttribute("tabindex", "-1");
  }, []);
  return (
    <Tooltip
      content={result}
      disabled={!settled}
      focusTarget={rowFocusTarget}
      side="right"
    >
      <m.li
        // Read in render, never cached, so a held key and reduced motion reach it.
        {...glide(order)}
        data-arrive="row"
        className="chat-row-item"
        onKeyDown={moveInList}
      >
        <ContextMenuTarget
          label={`Actions for ${chat.title}`}
          selected={active}
          menu={() => <ChatActionRows actions={actions} onOpen={open} />}
        >
          <Item asChild variant="navigator">
            <button
              ref={row}
              type="button"
              className="chat-row"
              data-chat-id={chat.id}
              data-settled={settled ? "" : undefined}
              data-needs-you={needsYou(chat.status) ? "" : undefined}
              tabIndex={tabStop ? 0 : -1}
              aria-current={active ? "true" : undefined}
              data-attention={strong ? "" : undefined}
              onClick={open}
            >
              {/* Said after the title: a row reads title, identity, status, context, time. */}
              {identity ? (
                <span className="chat-row-mark">
                  <AgentFace agent={identity} size={18} />
                </span>
              ) : (
                <HarnessMark
                  harness={chat.harness_id}
                  name={chat.harness_name}
                  className="chat-row-mark"
                  decorative
                />
              )}
              <RowTitle
                title={chat.title}
                query={query}
                identityName={
                  chat.started_agent_name ?? identity?.name ?? chat.harness_name
                }
              />
              <span className="chat-row-time">
                {chat.muted && <BellOff size={14} aria-hidden="true" />}
                {timeText}
              </span>
              <span className="chat-row-sub">
                <ChatStatus
                  status={displayStatus}
                  spinner
                  showCurrentStep={Boolean(
                    currentWork && displayStatus.detail === currentWork,
                  )}
                />
                <QuietTasks chat={chat} />
                <RowContext chat={chat} />
              </span>
              {chat.status.unseen && <span className="sr-only">, unread</span>}
              {chat.muted && <span className="sr-only">, muted</span>}
            </button>
          </Item>
        </ContextMenuTarget>
        <span
          ref={more}
          className="chat-row-more"
          data-open={menu ? "" : undefined}
        >
          <ChatMoreMenu
            rowAction
            actions={actions}
            label={`Actions for ${chat.title}`}
            open={menu}
            onOpenChange={setMenu}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              row.current?.focus();
            }}
          />
        </span>
        {actions.dialog}
        {linking && (
          <LinkPicker
            linked={[]}
            anchorClassName="chat-link-anchor"
            open={linking}
            onOpenChange={setLinking}
            onPick={(record) =>
              void client
                .addLink(chat.id, { kind: record.kind, id: record.id })
                .then(
                  () => onResult(null),
                  (reason: unknown) =>
                    onResult(chatFailure(reason, `link ${record.title}`)),
                )
            }
          />
        )}
      </m.li>
    </Tooltip>
  );
});

type Open =
  | {
      kind: "chat";
      id: string;
      from?: string;
      /** Opened from a system notification: its pending request takes focus. */
      notified?: boolean;
      /** Asked from outside: the sub-agent view to open in it (none: the Chat itself); `n` rises with each ask. */
      target?: ViewTarget;
    }
  | { kind: "new"; start?: ChatStart; n?: number }
  | null;

/** "← T-KQ12 /": back to the ticket the Chat was opened from. */
function TicketCrumb({
  reference,
  openTicket,
}: {
  reference: string;
  openTicket: ((reference: string) => void) | null;
}) {
  return (
    <Button
      variant="ghost"
      size="xs"
      aria-label={`Back to ${reference}`}
      onClick={() => openTicket?.(reference)}
    >
      <ArrowLeft aria-hidden />
      <Reference>{reference}</Reference>
      <span aria-hidden="true">/</span>
    </Button>
  );
}

/**
 * The Chats screen: the list of one scope beside the open Chat or New Chat,
 * in the same split the ticket workspace uses. Leaving this screen detaches
 * the view only; the host keeps the work running.
 */
export function ChatsView({
  newChatRequest = 0,
  projects,
  plans = [],
  active = true,
  beside: besideRecord,
  besideChat,
  onBeside,
  onOpenChatChange,
}: {
  projects?: readonly Project[];
  /** For the ticket open beside a Chat. */
  plans?: Plan[];
  /** This is the view on screen: a ticket beside a Chat is mounted only then. */
  active?: boolean;
  /**
   * The ticket open beside the Chat, when the window history owns it: Back and
   * Forward open and close it. Without `onBeside` the view keeps it itself.
   */
  beside?: string | null;
  /** The Chat that `beside` was opened from; it never opens beside another Chat. */
  besideChat?: string | null;
  /** A ticket opened beside the Chat ("open"), or the one beside it closed. */
  onBeside?: (
    reference: string | null,
    how: "open" | "close",
    chatId?: string | null,
  ) => void;
  /** Reports the open Chat id (or `null` on empty list / New Chat draft). */
  onOpenChatChange?: (chatId: string | null) => void;
  /** Rises when New Chat is chosen elsewhere, such as the sidebar's compose menu. */
  newChatRequest?: number;
}) {
  const [scope, setScope] = useState<Retention>("active");
  const [query, setQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [filter, setFilter] = useState<ChatFilter>("all");
  const [filtersOpen, setFiltersOpen] = useState(false);
  const filtersId = useId();
  const [listCollapsed, setListCollapsed] = useState(false);
  const listId = useId();
  const searchButton = useRef<HTMLButtonElement>(null);
  const restoreSearchFocus = useRef(false);
  const collapseButton = useRef<HTMLButtonElement>(null);
  const expandButton = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState<Open>(null);
  const openChatId = open?.kind === "chat" ? open.id : null;
  useEffect(() => {
    onOpenChatChange?.(openChatId);
  }, [onOpenChatChange, openChatId]);
  useEffect(() => {
    return () => {
      onOpenChatChange?.(null);
    };
  }, [onOpenChatChange]);
  const takenOver = useTakenOverLine(openChatId);
  const discussionSource = useDiscussionSource(openChatId);
  const [expanded, setExpanded] = useState(false);
  // A ticket opened from a Chat's chip opens beside it; the Chat takes the
  // list's place until the ticket closes. The shell's own navigation is still
  // for the crumb back to a ticket and for Expand, which leave this view.
  const openInShell = useContext(TicketNavigation);
  const discussionReturn = useDiscussionReturn(openInShell);
  const [ownBeside, setOwnBeside] = useState<string | null>(null);
  const beside = onBeside
    ? besideRecord && (!besideChat || openChatId === besideChat)
      ? besideRecord
      : null
    : ownBeside;
  const setBeside = (
    reference: string | null,
    how: "open" | "close" = "open",
  ) => {
    if (onBeside) {
      onBeside(reference, how, how === "open" ? openChatId : null);
    } else {
      setOwnBeside(reference);
    }
  };
  const opener = useRef<{
    element: HTMLElement;
    directReference: string | undefined;
  } | null>(null);
  const [seenRequest, setSeenRequest] = useState(0);
  /** Rises when New Chat is asked for: its message box takes focus. */
  const [newFocus, setNewFocus] = useState(0);
  const statusLine = useStatusLine();
  const mainTabs = useOptionalMainObjectTabs();
  const [failure, setFailure] = useState<ChatFailureNotice | null>(null);
  // A clicked notification opens its Chat under its own list, title focused.
  // The screen mounts on its first visit, so a request present at mount is the
  // one that brought the person here.
  const { openRequest, chatRequest } = useChatRequests();
  const [seenOpen, setSeenOpen] = useState(0);
  if (openRequest && seenOpen !== openRequest.n) {
    setSeenOpen(openRequest.n);
    setScope(openRequest.request.retention);
    // The Chat may already be open with a ticket beside it, which would keep
    // the requested Chat hidden where the two do not fit.
    if (!onBeside) setOwnBeside(null);
    setOpen({
      kind: "chat",
      id: openRequest.request.chat_id,
      notified: true,
      // Always the Chat itself, even when it is already open on a sub-agent's
      // view: negative, so it never equals a ticket's ask (they count up from 1).
      target: { agent: null, n: -openRequest.n },
    });
  }
  // Requests from other views open a Chat or bring its draft to New Chat.
  const [seenChat, setSeenChat] = useState(0);
  if (chatRequest && seenChat !== chatRequest.n) {
    setSeenChat(chatRequest.n);
    const request = chatRequest.request;
    if (request.kind === "open") {
      setScope(request.retention);
      if (!onBeside) setOwnBeside(null);
      setOpen({
        kind: "chat",
        id: request.chatId,
        ...(request.from && { from: request.from }),
        target: {
          agent: request.subAgent ?? null,
          n: chatRequest.n,
          ...(request.requestId && { requestId: request.requestId }),
          ...(request.messageId && { messageId: request.messageId }),
        },
      });
    } else {
      setScope("active");
      setOpen({
        kind: "new",
        ...(request.start && { start: request.start }),
        n: chatRequest.n,
      });
    }
  }
  if (seenRequest !== newChatRequest) {
    setSeenRequest(newChatRequest);
    setScope("active");
    setOpen({ kind: "new" });
    setNewFocus((count) => count + 1);
  }
  const list = useChatList(scope, active);
  const listChats = list?.chats;
  const agent = useAgentFilter(listChats);
  const agentRecords = useAgentRecords(agent.identityByChat.size > 0);
  const clearFilters = () => {
    setFilter("all");
    agent.reset();
    setFiltersOpen(false);
  };
  const rootChats = useMemo(
    () => (listChats ?? []).filter((chat) => !chat.sub_agent),
    [listChats],
  );
  const term = query.trim().toLowerCase();
  // The open Chat keeps its row and place after it is answered or read, until
  // another one is opened.
  const openChat = rootChats.find((chat) => chat.id === openChatId);
  const [held, setHeld] = useState<HeldRow | null>(null);
  const holds =
    !!held && held.id === openChatId && held.view === `${scope}:${filter}`;
  if (
    openChat &&
    (needsYou(openChat.status) ||
      (filter === "unread" && openChat.status.unseen)) &&
    (!holds || held.at !== openChat.updated_at)
  )
    setHeld({
      id: openChat.id,
      view: `${scope}:${filter}`,
      tier: rowTier(openChat),
      at: openChat.updated_at,
    });
  else if (held && !holds) setHeld(null);
  const activeHeld = holds ? held : null;
  const agentMatches = agent.matches;
  const placed = useMemo(
    () =>
      rootChats
        .filter(
          (chat) =>
            matchesChat(
              chat,
              term,
              activeHeld && chat.id === activeHeld.id ? "all" : filter,
            ) && agentMatches(chat),
        )
        .map((chat) => {
          const kept =
            activeHeld && chat.id === activeHeld.id ? activeHeld : null;
          const tier = Math.min(rowTier(chat), kept?.tier ?? 3);
          const group =
            chat.pinned && chat.retention === "active"
              ? (0 as const)
              : tier === 0
                ? (1 as const)
                : tier < 3
                  ? (2 as const)
                  : (3 as const);
          // Running rows keep the order they were made in, so they do not trade
          // places each time an agent writes.
          const at =
            tier === 1 || tier === 2
              ? chat.created_at
              : (kept?.at ?? chat.updated_at);
          return {
            chat,
            group: scope === "active" ? group : (3 as const),
            tier,
            at: Date.parse(at),
            createdAtMs: Date.parse(chat.created_at),
          };
        })
        .sort(
          (a, b) =>
            a.group - b.group ||
            a.tier - b.tier ||
            b.at - a.at ||
            b.createdAtMs - a.createdAtMs ||
            a.chat.id.localeCompare(b.chat.id),
        ),
    [rootChats, term, activeHeld, filter, agentMatches, scope],
  );
  const groupCounts = useMemo(() => {
    const counts = new Map<0 | 1 | 2 | 3, number>();
    for (const item of placed)
      counts.set(item.group, (counts.get(item.group) ?? 0) + 1);
    return counts;
  }, [placed]);
  const order = useMemo(
    () => placed.map(({ chat, group }) => `${chat.id}:${group}`).join(),
    [placed],
  );
  const tabId = placed.some(({ chat }) => chat.id === openChatId)
    ? openChatId
    : placed[0]?.chat.id;
  const rowsRef = useRef<HTMLUListElement>(null);
  useLayoutEffect(() => {
    const rows = rowsRef.current;
    if (!rows) return;
    const measure = () => {
      // Overlay scrollbars take no room. Classic scrollbars use the row inset.
      const gutter = `${rows.offsetWidth - rows.clientWidth}px`;
      rows.style.setProperty("--chat-list-scrollbar", gutter);
    };
    measure();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(rows);
    return () => observer?.disconnect();
  }, []);
  const workspaceRef = useRef<HTMLDivElement>(null);
  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const [inspecting, setInspecting] = useState(false);
  const effectiveInspecting = open?.kind === "chat" && inspecting;
  const externalBeside = Boolean(beside && open?.kind !== "chat");
  const newDesignDraft =
    !externalBeside &&
    open?.kind === "new" &&
    open.start &&
    "design" in open.start;
  const shouldAutoCollapse = effectiveInspecting || newDesignDraft;
  const { connect: connectDraftLayout, width: draftLayoutWidth } =
    useContainerWidth();
  const showsDraftCanvas =
    newDesignDraft &&
    (draftLayoutWidth === 0 ||
      draftLayoutWidth >= MIN_NEW_DESIGN_CHAT_WIDTH + MIN_TABS_PANEL_WIDTH);
  const [inspectCollapseOverride, setInspectCollapseOverride] = useState<
    boolean | null
  >(null);
  if (!shouldAutoCollapse && inspectCollapseOverride !== null) {
    setInspectCollapseOverride(null);
  }
  const effectiveCollapsed = shouldAutoCollapse
    ? (inspectCollapseOverride ?? true)
    : listCollapsed;
  const single = narrow || expanded;
  const rail = !single && !externalBeside && effectiveCollapsed;
  const split = !single && !rail && !externalBeside;
  const listPanel = usePanelRef();
  const splitGroup = useRef<HTMLDivElement>(null);
  const listWidth = useRef(CHAT_LIST_DEFAULT_WIDTH);
  useEffect(() => {
    const group = splitGroup.current;
    if (!split || !group) return;
    let frame = 0;
    const restoreWidth = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const panel = listPanel.current;
        if (panel && Math.abs(panel.getSize().inPixels - listWidth.current) > 1)
          panel.resize(listWidth.current);
      });
    };
    restoreWidth();
    const observer =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(restoreWidth)
        : null;
    observer?.observe(group);
    return () => {
      observer?.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [split, listPanel]);
  const restoreToggleFocus = useRef(false);
  useLayoutEffect(() => {
    if (!restoreToggleFocus.current) return;
    restoreToggleFocus.current = false;
    (rail ? expandButton : collapseButton).current?.focus();
  }, [rail]);
  const toggleList = () => {
    restoreToggleFocus.current = true;
    if (shouldAutoCollapse) setInspectCollapseOverride(!effectiveCollapsed);
    else setListCollapsed(!listCollapsed);
  };
  const current = SCOPES.find((item) => item.id === scope) ?? SCOPES[0];
  const openKey = open?.kind === "chat" ? open.id : open?.kind;
  // The ticket belongs to the Chat it was opened from.
  const besideFor = useRef(openKey);
  const clearedRequest = useRef({
    open: seenOpen,
    chat: chatRequest?.request.kind === "open" ? seenChat : 0,
  });
  useLayoutEffect(() => {
    const nextChat = chatRequest?.request.kind === "open" ? seenChat : 0;
    const requested =
      clearedRequest.current.open !== seenOpen ||
      clearedRequest.current.chat !== nextChat;
    if (requested) {
      const asked =
        clearedRequest.current.chat !== nextChat && chatRequest?.request;
      clearedRequest.current = { open: seenOpen, chat: nextChat };
      besideFor.current = openKey;
      // A step's Chat is opened from its ticket to be read beside it.
      if (asked && asked.kind === "open" && asked.beside && asked.from)
        setBeside(asked.from);
      else setBeside(null, "close");
      return;
    }
    if (besideFor.current !== openKey) {
      besideFor.current = openKey;
      setBeside(null, "close");
      return;
    }
    // Back can land on an earlier Chat's beside-ticket step after another Chat
    // took the screen: drop that stale reference instead of showing it here.
    if (
      active &&
      onBeside &&
      besideRecord &&
      besideChat &&
      openChatId !== besideChat
    )
      onBeside(null, "close", null);
  });
  const stacked = useNarrowPane(workspaceRef, BESIDE_MIN_WIDTH);
  // The app's own opener, before this view puts tickets beside the Chat.
  const openInAllTickets = useContext(TicketNavigation);
  const chatContainerRef = useRef<HTMLDivElement>(null);
  const openBeside = (reference: string) => {
    if (!beside && document.activeElement instanceof HTMLElement) {
      const element = document.activeElement;
      opener.current = {
        element,
        directReference: element.matches(
          "[data-chat-ticket-toggle], .chat-linked [data-chat-ticket-link]",
        )
          ? reference
          : undefined,
      };
    }
    setBeside(reference);
  };
  // Restore the chip or its Context trigger if the popover closed on navigation.
  const closingBeside = useRef(false);
  const showsBeside = beside !== null;
  useLayoutEffect(() => {
    if (showsBeside) {
      workspaceRef.current
        ?.querySelector<HTMLElement>("#detail-heading")
        ?.focus({ preventScroll: true });
    } else if (closingBeside.current) {
      closingBeside.current = false;
      const source = opener.current?.element;
      const workspace = workspaceRef.current;
      const reference = opener.current?.directReference;
      // Inspection can replace the linked-record strip with the wide header.
      const equivalent =
        reference && workspace
          ? [
              ...workspace.querySelectorAll<HTMLElement>(
                "[data-chat-ticket-toggle], .chat-linked [data-chat-ticket-link]",
              ),
            ].find(
              (control) =>
                (control.dataset.chatTicketLink ??
                  control.dataset.chatTicketToggle) === reference &&
                !control.closest("[hidden], [inert]"),
            )
          : undefined;
      const chip =
        source?.isConnected && !source.closest("[hidden], [inert]")
          ? source
          : (equivalent ??
            workspace?.querySelector<HTMLElement>(
              "[data-header-context], .chat-linked [data-context]",
            ));
      (chip ?? document.getElementById("chat-heading"))?.focus({
        preventScroll: true,
      });
    }
  }, [showsBeside]);
  // A resize can hide the focused Chat without opening a new Ticket.
  useLayoutEffect(() => {
    if (
      active &&
      externalBeside &&
      stacked &&
      chatContainerRef.current?.contains(document.activeElement)
    ) {
      workspaceRef.current
        ?.querySelector<HTMLElement>("#detail-heading")
        ?.focus({ preventScroll: true });
    }
  }, [active, externalBeside, stacked]);
  // Opening a Chat moves focus to its title where the list is no longer beside it.
  const focusDetail = useRef(false);
  const focusedOpen = useRef(seenOpen);
  useLayoutEffect(() => {
    if (focusDetail.current || focusedOpen.current !== seenOpen)
      document.getElementById("chat-heading")?.focus();
    focusDetail.current = false;
    focusedOpen.current = seenOpen;
  }, [openKey, seenOpen]);
  const show = (next: Open) => {
    focusDetail.current = single && next !== null;
    if (!next) setExpanded(false);
    setOpen(next);
  };
  const openRow = useSteady((id: string) => show({ kind: "chat", id }));
  // New Chat rests in the empty detail pane (U1): the pencil and the sidebar's
  // New Chat put the person in its message box rather than mounting it anew.
  const startNew = () => {
    show({ kind: "new" });
    setNewFocus((count) => count + 1);
  };
  // Closing a Chat returns focus to its row, as closing a ticket does.
  const closed = useRef<string | null>(null);
  useLayoutEffect(() => {
    const id = closed.current;
    closed.current = null;
    if (!id) return;
    [
      ...(workspaceRef.current?.querySelectorAll<HTMLElement>(".chat-row") ??
        []),
    ]
      .find((row) => row.dataset.chatId === id)
      ?.focus();
  }, [open]);

  useLayoutEffect(() => {
    if (!restoreSearchFocus.current || searchOpen) return;
    restoreSearchFocus.current = false;
    searchButton.current?.focus();
  }, [searchOpen]);
  const closeSearch = () => {
    restoreSearchFocus.current = true;
    setQuery("");
    setSearchOpen(false);
  };
  const listPane = (
    <section
      id={listId}
      className="ticket-list chat-pane chat-list-pane"
      aria-label="Chat list"
    >
      <PaneHeader
        title={current?.title ?? "Chats"}
        titleControl={(title) => (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button data-chat-list-scope="" variant="ghost" size="compact">
                <span className="truncate">{title}</span>
                <DesktopIcon name="ChevronDown" size={14} />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuRadioGroup
                value={scope}
                onValueChange={(next) => {
                  setScope(next as Retention);
                  clearFilters();
                  show(null);
                }}
              >
                {SCOPES.map((item) => {
                  const Icon =
                    item.id === "archived"
                      ? Archive
                      : item.id === "trashed"
                        ? Trash2
                        : MessagesSquare;
                  return (
                    <DropdownMenuRadioItem key={item.id} value={item.id}>
                      <Icon aria-hidden="true" />
                      {item.title}
                    </DropdownMenuRadioItem>
                  );
                })}
              </DropdownMenuRadioGroup>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
        titleEditor={
          searchOpen ? (
            <NavigatorSearch
              clearable={false}
              aria-label="Search Chats"
              placeholder="Search Chats…"
              value={query}
              onValueChange={setQuery}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  closeSearch();
                }
              }}
            />
          ) : undefined
        }
        count={
          !searchOpen &&
          list?.known && (
            <>
              {/* One child, so the number crossfades; the noun is for readers. */}
              <span className="sr-only">
                <Count>{placed.length}</Count> chats
              </span>
            </>
          )
        }
        actions={
          <>
            {!single && !beside && (
              <IconButton
                ref={collapseButton}
                data-chat-list-collapse=""
                size="icon-compact"
                label="Collapse Chat list"
                aria-expanded={!rail}
                aria-controls={listId}
                onClick={toggleList}
              >
                <PanelLeftClose />
              </IconButton>
            )}
            {scope === "active" && !searchOpen && (
              <IconButton
                data-chat-list-filter=""
                size="icon-compact"
                label="Filter Chats"
                tooltipLabel={
                  filter !== "all" || agent.active
                    ? "Clear Chat filters"
                    : "Filter Chats"
                }
                aria-expanded={filtersOpen}
                aria-controls={filtersId}
                data-filtered={
                  filter !== "all" || agent.active ? "" : undefined
                }
                onClick={() => {
                  if (filtersOpen) clearFilters();
                  else setFiltersOpen(true);
                }}
              >
                <DesktopIcon name="ListFilter" />
              </IconButton>
            )}
            {searchOpen ? (
              <IconButton
                size="icon-compact"
                label="Close search"
                onClick={closeSearch}
              >
                <DesktopIcon name="X" />
              </IconButton>
            ) : (
              <>
                <IconButton
                  ref={searchButton}
                  size="icon-compact"
                  label="Search Chats"
                  onClick={() => setSearchOpen(true)}
                >
                  <Search />
                </IconButton>
                <IconButton
                  size="icon-compact"
                  label="New Chat"
                  onClick={startNew}
                >
                  <DesktopIcon name="MessageSquarePlus" />
                </IconButton>
              </>
            )}
          </>
        }
      />
      {scope === "active" && (
        <div className="chat-list-filters" id={filtersId} hidden={!filtersOpen}>
          <SegmentedControl
            className="w-full"
            aria-label="Filter Chats"
            options={FILTER_OPTIONS}
            value={filter}
            onValueChange={setFilter}
          />
          {agent.control}
        </div>
      )}
      {failure && (
        <div className="chat-list-alert">
          <FailureAlert
            size="compact"
            failure={failure.failure}
            {...(failure.retry && { onRetry: failure.retry })}
          />
        </div>
      )}
      {!list && (
        <div role="status" aria-label="Loading Chats" aria-busy="true">
          <ul className="chat-rows" aria-hidden="true">
            {scope === "active" && (
              <li className="chat-list-group">
                <Skeleton className="h-4 w-16" />
              </li>
            )}
            {[0, 1, 2].map((index) => (
              <li key={index} className="chat-row-item">
                <Item asChild variant="navigator">
                  <div className="chat-row">
                    <Skeleton className="size-4" shape="circle" />
                    <Skeleton className="h-5 w-32 max-w-full" />
                    <Skeleton className="h-4 w-8" />
                    <span className="chat-row-sub">
                      <Skeleton className="h-4 w-24" />
                    </span>
                  </div>
                </Item>
              </li>
            ))}
          </ul>
        </div>
      )}
      {list?.error && list.known && (
        <div className="chat-list-alert">
          <FailureAlert
            size="compact"
            failure={list.error}
            onRetry={list.retry}
          />
        </div>
      )}
      {list?.error && !list.known && (
        <FailureState failure={list.error} onRetry={list.retry} />
      )}
      {list && !list.error && rootChats.length === 0 && (
        <ChatListEmpty scope={scope} />
      )}
      {list && !list.error && rootChats.length > 0 && placed.length === 0 && (
        <EmptyState size="hint" className="my-12" title="No matching Chats" />
      )}
      <ul ref={rowsRef} className="chat-rows q-scroll" aria-label="Chats">
        {list &&
          placed.map(({ chat, group }, index) => (
            <Fragment key={chat.id}>
              {scope === "active" && placed[index - 1]?.group !== group && (
                <li className="chat-list-group" role="presentation">
                  <span className="chat-list-group-label">
                    {TRIAGE_GROUPS[group]}
                  </span>
                  <Count>{groupCounts.get(group) ?? 0}</Count>
                </li>
              )}
              <ChatRow
                chat={chat}
                identity={agentRecords?.get(
                  agent.identityByChat.get(chat.id) ?? "",
                )}
                order={order}
                active={open?.kind === "chat" && open.id === chat.id}
                tabStop={tabId === chat.id}
                onOpen={openRow}
                onResult={setFailure}
                query={term}
              />
            </Fragment>
          ))}
      </ul>
    </section>
  );
  const inspectorHasBeside = Boolean(open?.kind === "chat" && beside && active);
  const besideTicket =
    inspectorHasBeside && beside
      ? {
          reference: beside,
          projects: projects ?? [],
          plans,
          onSelect: (reference: string) => setBeside(reference),
          onExpand: () => {
            setBeside(null, "close");
            openInShell?.(beside);
          },
          onClose: (reason = "dismiss") => {
            if (reason !== "back") closingBeside.current = true;
            setBeside(null, "close");
          },
        }
      : undefined;
  const closeOpenChat = () => {
    if (open?.kind === "chat") closed.current = open.id;
    show(null);
  };
  const paneProps = {
    // A narrow window has one pane, so expanded says nothing there.
    expanded: expanded && !externalBeside && !narrow,
    single,
    onExpand: () => setExpanded(true),
    onReturn: () => {
      // Expanded returns to the split; a narrow window returns to the list.
      if (expanded && !narrow) setExpanded(false);
      else closeOpenChat();
    },
    onClose: closeOpenChat,
  };
  const openBesideSteady = useSteady(openBeside);
  const openInAll = useSteady((reference: string) =>
    openInAllTickets?.(reference),
  );
  const openInAllSteady = openInAllTickets ? openInAll : null;
  const newChat = useSteady(startNew);
  const expandPane = useSteady(paneProps.onExpand);
  const returnPane = useSteady(paneProps.onReturn);
  const closePane = useSteady(paneProps.onClose);
  const detailPane =
    open?.kind === "chat" ? (
      <ChatDetail
        key={open.id}
        id={open.id}
        title={list?.chats.find((item) => item.id === open.id)?.title}
        notice={takenOver}
        visible={active}
        besideTicket={besideTicket}
        onInspectingChange={setInspecting}
        onNewChat={newChat}
        expanded={paneProps.expanded}
        single={paneProps.single}
        onExpand={expandPane}
        onReturn={returnPane}
        onClose={closePane}
        {...(discussionSource && {
          crumb: (
            <DiscussionCrumb
              source={discussionSource}
              openTicket={openInShell}
            />
          ),
          onDiscussion: () => discussionReturn.back(discussionSource),
          discussionId: discussionSource.discussion_id,
          quote: (place) => (
            <>
              <AgentSourceQuote place={place} openTicket={openInShell} />
              {discussionReturn.viewer}
            </>
          ),
        })}
        {...(open.from && {
          crumb: <TicketCrumb reference={open.from} openTicket={openInShell} />,
        })}
        {...(open.target && { target: open.target })}
        focusRequest={Boolean(open.notified)}
      />
    ) : (
      // With nothing open the detail pane is New Chat itself (U1), one
      // instance, so asking for it keeps what was typed and nothing moves.
      <NewChat
        key={open?.n ?? 0}
        projects={projects}
        {...paneProps}
        resting={!open}
        focusRequest={newFocus}
        {...(open?.start && { start: open.start })}
        {...(open?.start &&
          "ticket" in open.start && {
            crumb: (
              <TicketCrumb
                reference={open.start.ticket.reference}
                openTicket={openInShell}
              />
            ),
          })}
        onCreated={(id) => {
          setScope("active");
          show({ kind: "chat", id });
          // Its tab "New Design" goes on beside the Chat it just made.
          if (open?.start && "design" in open.start)
            mainTabs?.registry
              .forOwner({ kind: "chat", id })
              .open(newDesignTarget(id), { keep: true });
        }}
      />
    );
  // One tree at every width and in Expanded (DESIGN §5): the pane that is not
  // shown is hidden with CSS, so New Chat's links, folder and harness check,
  // an open Chat and the list's scroll survive a mode change.
  return (
    <div ref={workspaceRef} className="plan-workspace">
      <div
        className="ticket-workspace chats-workspace"
        data-single={
          externalBeside || rail
            ? "detail"
            : single
              ? open
                ? "detail"
                : "list"
              : undefined
        }
      >
        {rail && (
          <div className="chats-rail flex w-12 flex-none flex-col items-center gap-1 border-r pt-2.5">
            <IconButton
              ref={expandButton}
              size="icon-compact"
              label="Expand Chat list"
              aria-expanded={false}
              aria-controls={listId}
              onClick={toggleList}
            >
              <DesktopIcon name="MessageSquareText" />
            </IconButton>
            <IconButton size="icon-compact" label="New Chat" onClick={startNew}>
              <DesktopIcon name="MessageSquarePlus" />
            </IconButton>
          </div>
        )}
        <ResizablePanelGroup
          orientation="horizontal"
          // The handle is hidden in single mode; left enabled, the panel
          // library would still claim presses near it.
          disabled={!split}
          elementRef={splitGroup}
          onLayoutChanged={(layout, meta) => {
            if (!meta.isUserInteraction || !split) return;
            const share = layout["chat-list"];
            const width = splitGroup.current?.clientWidth;
            if (share && width) listWidth.current = (share / 100) * width;
          }}
        >
          <ResizablePanel
            id="chat-list"
            minSize={248}
            defaultSize={CHAT_LIST_DEFAULT_WIDTH}
            groupResizeBehavior="preserve-pixel-size"
            panelRef={listPanel}
          >
            {listPane}
          </ResizablePanel>
          <ResizableHandle aria-label="Resize Chat list" />
          <ResizablePanel id="chat-detail" minSize={480} style={PANEL_STYLE}>
            {/* The Chat stays in this one place whether or not a ticket is
                beside it, so its draft and scroll never move. */}
            <TicketNavigation.Provider value={openBesideSteady}>
              <AllTicketsNavigation.Provider value={openInAllSteady}>
                <BesideTicket.Provider value={beside}>
                  <div
                    className="chat-beside"
                    ref={newDesignDraft ? connectDraftLayout : undefined}
                    data-beside={
                      externalBeside
                        ? stacked
                          ? "stacked"
                          : "split"
                        : undefined
                    }
                  >
                    <div ref={chatContainerRef} className="chat-beside-chat">
                      {detailPane}
                    </div>
                    {showsDraftCanvas && (
                      <NewDesignPane
                        canvasWidth={draftLayoutWidth}
                        onClose={() => {
                          show({ kind: "new" });
                          statusLine.show({ message: NOTHING_MADE });
                        }}
                      />
                    )}
                    {externalBeside && beside && active && (
                      <ChatTicketPane
                        reference={beside}
                        chatTitle={
                          list?.chats.find((row) => row.id === openKey)
                            ?.title ?? "Chat"
                        }
                        docked={!stacked}
                        projects={projects ?? []}
                        plans={plans}
                        onSelect={(reference) => setBeside(reference)}
                        onExpand={() => {
                          setBeside(null, "close");
                          openInShell?.(beside);
                        }}
                        onClose={() => {
                          closingBeside.current = true;
                          setBeside(null, "close");
                        }}
                      />
                    )}
                  </div>
                </BesideTicket.Provider>
              </AllTicketsNavigation.Provider>
            </TicketNavigation.Provider>
          </ResizablePanel>
        </ResizablePanelGroup>
      </div>
    </div>
  );
}

function ChatListEmpty({ scope }: { scope: Retention }) {
  const copy = emptyCopy(EMPTY[scope]);
  if (scope === "archived")
    return <EmptyState size="hint" className="my-12" title={copy.title} />;
  return (
    <EmptyState
      icon={scope === "trashed" ? <Trash2 /> : <MessagesSquare />}
      title={copy.title}
      description={copy.sentence}
    />
  );
}
