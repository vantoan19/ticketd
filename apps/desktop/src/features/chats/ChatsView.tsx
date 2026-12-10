import { Item } from "@/components/ui/item";
import { EmptyState } from "@/components/ui/empty-state";
import { emptyCopy } from "@/lib/empty-copy";
import {
  Fragment,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { m } from "motion/react";
import { glide } from "@/components/ui/row-motion";
import {
  Activity,
  Archive,
  ArrowLeft,
  ArrowRight,
  BellOff,
  ChevronDown,
  MessagesSquare,
  PanelLeftClose,
  PanelLeftOpen,
  Search,
  SquarePen,
  Trash2,
  X,
} from "lucide-react";
import { attachQuietScroll } from "@/features/tickets/detail-scroll";
import { Button } from "@/components/ui/button";
import { Reference } from "@/components/ui/reference";
import { BesideTicket, TicketNavigation } from "@/features/tickets/navigation";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import type { Plan } from "@/lib/api/plans";
import type { Project } from "@/lib/api/client";
import type { ChatStart } from "@/features/chats/ticket-chat";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import type { ChatFailureNotice } from "@/features/chats/failure";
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
import { useNow } from "@/lib/use-now";
import type { ChatSummary, Retention } from "@/features/chats/client";
import { useTakenOverLine } from "@/features/automations/use-taken-over-line";
import { ChatDetail, type ViewTarget } from "@/features/chats/ChatDetail";
import { ChatActionsMenu } from "@/features/chats/ChatActionsMenu";
import { Tooltip } from "@/components/ui/tooltip";
import { tasksWords } from "@/features/chats/background-tasks";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { chatTime, emphasised, isLive } from "@/features/chats/model";
import { NewChat } from "@/features/chats/NewChat";
import { useChatFeature, useChatList } from "@/features/chats/use-chats";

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
/** The list pane's 300px plus the detail pane's 480px: below this one pane shows. */
const STACK_MIN_WIDTH = 780;
/** The Chat's 480px plus the ticket's 520px: below this the ticket replaces the Chat. */
const BESIDE_MIN_WIDTH = 1000;
const PANEL_STYLE = {
  display: "flex",
  flexDirection: "column",
  overflow: "hidden",
} as const;
type ChatFilter = "all" | "working" | "unread";

function matchesChat(chat: ChatSummary, query: string, filter: ChatFilter) {
  if (
    // Monitoring Chats are under Working too; their row says Monitoring.
    (filter === "working" &&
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
        <StatusIcon status={ticket.status} size={12} decorative />
        <Reference>{ticket.reference}</Reference>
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

function ChatRow({
  chat,
  active,
  tabStop,
  now,
  order,
  onOpen,
  onResult,
}: {
  chat: ChatSummary;
  active: boolean;
  /** The row the list's one Tab stop lands on. */
  tabStop: boolean;
  now: number;
  /** Rows are measured for a glide only when the list's layout changes. */
  order: string;
  onOpen: () => void;
  onResult: (failure: ChatFailureNotice | null) => void;
}) {
  const row = useRef<HTMLButtonElement>(null);
  const [menu, setMenu] = useState(false);
  const strong = emphasised(chat.status);
  const more = useRef<HTMLSpanElement>(null);
  // The actions are reached with Right Arrow, not Tab.
  useLayoutEffect(() => {
    more.current?.querySelector("button")?.setAttribute("tabindex", "-1");
  });
  return (
    <m.li
      // Read in render, never cached, so a held key and reduced motion reach it.
      {...glide(order)}
      data-arrive="row"
      className="chat-row-item"
      onKeyDown={moveInList}
    >
      <Item asChild variant="navigator">
        <button
          ref={row}
          type="button"
          className="chat-row"
          data-chat-id={chat.id}
          tabIndex={tabStop ? 0 : -1}
          aria-current={active ? "true" : undefined}
          data-attention={strong ? "" : undefined}
          onClick={onOpen}
          onKeyDown={(event) => {
            // The standard keys for a context menu open the row's actions.
            if (
              event.key === "ContextMenu" ||
              (event.shiftKey && event.key === "F10")
            ) {
              event.preventDefault();
              setMenu(true);
            }
          }}
        >
          {/* Said after the title: a row reads title, harness, status, context, time. */}
          <HarnessMark
            harness={chat.harness_id}
            name={chat.harness_name}
            className="chat-row-mark"
            decorative
          />
          <span className="chat-row-title">
            {chat.title}
            <span className="sr-only">, {chat.harness_name},</span>
          </span>
          <span className="chat-row-time">
            {chat.muted && <BellOff size={14} aria-hidden="true" />}
            {chatTime(chat.updated_at, now)}
          </span>
          <span className="chat-row-sub">
            <ChatStatus
              status={
                chat.current_step && chat.status.word === "Working"
                  ? {
                      ...chat.status,
                      detail: [chat.status.detail, chat.current_step]
                        .filter(Boolean)
                        .join(" · "),
                    }
                  : chat.status
              }
              activity={chat.activity}
              spinner
            />
            <QuietTasks chat={chat} />
            <RowContext chat={chat} />
          </span>
          {chat.status.unseen && <span className="sr-only">, unread</span>}
          {chat.muted && <span className="sr-only">, muted</span>}
        </button>
      </Item>
      <span
        ref={more}
        className="chat-row-more"
        data-open={menu ? "" : undefined}
      >
        <ChatActionsMenu
          rowAction
          chat={{ ...chat, unseen: chat.status.unseen }}
          label={`Actions for ${chat.title}`}
          open={menu}
          onOpenChange={setMenu}
          onCloseAutoFocus={(event) => {
            event.preventDefault();
            row.current?.focus();
          }}
          onResult={onResult}
        />
      </span>
    </m.li>
  );
}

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
  /** Rises when New Chat is chosen elsewhere, such as the sidebar's compose menu. */
  newChatRequest?: number;
}) {
  const [scope, setScope] = useState<Retention>("active");
  const [query, setQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [filter, setFilter] = useState<ChatFilter>("all");
  const [listCollapsed, setListCollapsed] = useState(false);
  const listId = useId();
  const searchButton = useRef<HTMLButtonElement>(null);
  const restoreSearchFocus = useRef(false);
  const collapseButton = useRef<HTMLButtonElement>(null);
  const expandButton = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState<Open>(null);
  const openChatId = open?.kind === "chat" ? open.id : null;
  const takenOver = useTakenOverLine(openChatId);
  const [expanded, setExpanded] = useState(false);
  // A ticket opened from a Chat's chip opens beside it; the Chat takes the
  // list's place until the ticket closes. The shell's own navigation is still
  // for the crumb back to a ticket and for Expand, which leave this view.
  const openInShell = useContext(TicketNavigation);
  const [ownBeside, setOwnBeside] = useState<string | null>(null);
  const [lastBesideByChat, setLastBesideByChat] = useState<{
    chatId: string;
    reference: string;
  } | null>(null);
  const beside = onBeside
    ? besideRecord && (!besideChat || openChatId === besideChat)
      ? besideRecord
      : null
    : ownBeside;
  const setBeside = (
    reference: string | null,
    how: "open" | "close" = "open",
  ) => {
    if (reference && openChatId) {
      setLastBesideByChat({ chatId: openChatId, reference });
    }
    if (onBeside) {
      onBeside(reference, how, how === "open" ? openChatId : null);
    } else {
      setOwnBeside(reference);
    }
  };
  const opener = useRef<HTMLElement | null>(null);
  const [seenRequest, setSeenRequest] = useState(0);
  /** Rises when New Chat is asked for: its message box takes focus. */
  const [newFocus, setNewFocus] = useState(0);
  const [failure, setFailure] = useState<ChatFailureNotice | null>(null);
  // A clicked notification opens its Chat under its own list, title focused.
  // The screen mounts on its first visit, so a request present at mount is the
  // one that brought the person here.
  const { openRequest, chatRequest } = useChatFeature();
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
  const list = useChatList(scope);
  const term = query.trim().toLowerCase();
  const placed = (list?.chats ?? [])
    .filter((chat) => matchesChat(chat, term, filter))
    .map((chat) => {
      const group =
        chat.pinned && chat.retention === "active" ? 0 : isLive(chat) ? 1 : 2;
      return { chat, group: scope === "active" ? group : 2 };
    })
    .sort(
      (a, b) =>
        a.group - b.group ||
        Date.parse(b.chat.created_at) - Date.parse(a.chat.created_at) ||
        a.chat.id.localeCompare(b.chat.id),
    );
  const order = placed.map(({ chat, group }) => `${chat.id}:${group}`).join();
  const tabId = placed.some(({ chat }) => chat.id === openChatId)
    ? openChatId
    : placed[0]?.chat.id;
  const now = useNow();
  const workspaceRef = useRef<HTMLDivElement>(null);
  const narrow = useNarrowPane(workspaceRef, STACK_MIN_WIDTH);
  const single = narrow || expanded;
  const rail = !single && !beside && listCollapsed;
  const restoreToggleFocus = useRef(false);
  useLayoutEffect(() => {
    if (!restoreToggleFocus.current) return;
    restoreToggleFocus.current = false;
    (rail ? expandButton : collapseButton).current?.focus();
  }, [rail]);
  const toggleList = () => {
    restoreToggleFocus.current = true;
    setListCollapsed(!listCollapsed);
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
      clearedRequest.current = { open: seenOpen, chat: nextChat };
      besideFor.current = openKey;
      setBeside(null, "close");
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
  const openChatSummary =
    open?.kind === "chat"
      ? list?.chats.find((item) => item.id === open.id)
      : undefined;
  const toggleReference =
    open?.kind === "chat"
      ? (beside ??
        (lastBesideByChat?.chatId === open.id
          ? lastBesideByChat.reference
          : undefined) ??
        openChatSummary?.tickets[0]?.reference)
      : undefined;
  const [ticketToggleHost, setTicketToggleHost] = useState<HTMLElement | null>(
    null,
  );
  const chatContainerRef = useRef<HTMLDivElement | null>(null);
  const updateToggleHost = useCallback(() => {
    const next =
      chatContainerRef.current?.querySelector<HTMLElement>(
        ".detail-header .detail-title-group",
      ) ?? null;
    setTicketToggleHost((prev) => (prev === next ? prev : next));
  }, []);
  const setChatContainer = useCallback(
    (node: HTMLDivElement | null) => {
      chatContainerRef.current = node;
      updateToggleHost();
    },
    [updateToggleHost],
  );
  useEffect(() => {
    const node = chatContainerRef.current;
    if (!node || typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(updateToggleHost);
    observer.observe(node, { childList: true, subtree: true });
    return () => observer.disconnect();
  }, [updateToggleHost]);
  useEffect(() => {
    if (!active) return;
    const chatScroller = workspaceRef.current?.querySelector<HTMLElement>(
      ".chat-beside-chat .chat-scroll",
    );
    if (!chatScroller) return;
    chatScroller.classList.add("q-scroll");
    return attachQuietScroll(chatScroller);
  }, [active, openKey, beside]);
  const openBeside = (reference: string) => {
    if (!beside && document.activeElement instanceof HTMLElement)
      opener.current = document.activeElement;
    if (openChatId) {
      setLastBesideByChat({ chatId: openChatId, reference });
    }
    setBeside(reference);
  };
  // Opening takes focus to the ticket; closing gives it back to the chip.
  const closingBeside = useRef(false);
  const showsBeside = beside !== null;
  useLayoutEffect(() => {
    if (showsBeside) {
      workspaceRef.current
        ?.querySelector<HTMLElement>("#detail-heading")
        ?.focus({ preventScroll: true });
    } else if (closingBeside.current) {
      closingBeside.current = false;
      const chip = opener.current?.isConnected ? opener.current : null;
      (chip ?? document.getElementById("chat-heading"))?.focus();
    }
  }, [showsBeside]);
  // A resize can hide the focused Chat without opening a new Ticket.
  useLayoutEffect(() => {
    if (
      active &&
      showsBeside &&
      stacked &&
      chatContainerRef.current?.contains(document.activeElement)
    ) {
      workspaceRef.current
        ?.querySelector<HTMLElement>("#detail-heading")
        ?.focus({ preventScroll: true });
    }
  }, [active, showsBeside, stacked]);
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
  const workingCount = (list?.chats ?? []).filter(
    (chat) => isLive(chat) || chat.status.rank === "monitoring",
  ).length;
  const unreadCount = (list?.chats ?? []).filter(
    (chat) => chat.status.unseen,
  ).length;
  const filterOptions: SegmentedOption<ChatFilter>[] = [
    { value: "all", label: "All" },
    {
      value: "working",
      label: "Working",
      ...(workingCount > 0 && { count: workingCount }),
    },
    {
      value: "unread",
      label: "Unread",
      ...(unreadCount > 0 && { unread: `${unreadCount} unread` }),
    },
  ];

  const listPane = (
    <section
      id={listId}
      className="ticket-list chat-pane"
      aria-label="Chat list"
    >
      <PaneHeader
        title={current?.title ?? "Chats"}
        titleControl={(title) => (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="sm">
                <span className="truncate">{title}</span>
                <ChevronDown aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuRadioGroup
                value={scope}
                onValueChange={(next) => {
                  setScope(next as Retention);
                  setFilter("all");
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
              <Count>{placed.length}</Count>
              <span className="sr-only"> chats</span>
            </>
          )
        }
        actions={
          <>
            {searchOpen ? (
              <IconButton label="Close search" onClick={closeSearch}>
                <X aria-hidden />
              </IconButton>
            ) : (
              <IconButton
                ref={searchButton}
                label="Search Chats"
                onClick={() => setSearchOpen(true)}
              >
                <Search aria-hidden />
              </IconButton>
            )}
            {!single && !beside && (
              <IconButton
                ref={collapseButton}
                label="Collapse Chat list"
                aria-expanded={!rail}
                aria-controls={listId}
                onClick={toggleList}
              >
                <PanelLeftClose aria-hidden />
              </IconButton>
            )}
            {!searchOpen && (
              <IconButton label="New Chat" onClick={startNew}>
                <SquarePen aria-hidden />
              </IconButton>
            )}
          </>
        }
      />
      {scope === "active" && (
        <div className="chat-list-filters">
          <SegmentedControl
            className="w-full"
            aria-label="Filter Chats"
            options={filterOptions}
            value={filter}
            onValueChange={setFilter}
          />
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
      {list && !list.error && list.chats.length === 0 && (
        <ChatListEmpty scope={scope} />
      )}
      {list && !list.error && list.chats.length > 0 && placed.length === 0 && (
        <EmptyState size="hint" className="my-12" title="No matching Chats" />
      )}
      <ul className="chat-rows" aria-label="Chats">
        {list &&
          placed.map(({ chat, group }, index) => (
            <Fragment key={chat.id}>
              {scope === "active" && placed[index - 1]?.group !== group && (
                <li
                  className="chat-list-group text-xs text-muted-foreground"
                  role="presentation"
                >
                  {["Pinned Chats", "Working", "Not working"][group]}
                </li>
              )}
              <ChatRow
                chat={chat}
                now={now}
                order={order}
                active={open?.kind === "chat" && open.id === chat.id}
                tabStop={tabId === chat.id}
                onOpen={() => show({ kind: "chat", id: chat.id })}
                onResult={setFailure}
              />
            </Fragment>
          ))}
      </ul>
    </section>
  );
  const paneProps = {
    expanded: expanded && !beside,
    single,
    onExpand: () => setExpanded(true),
    onReturn: () => {
      // Expanded returns to the split; a narrow window returns to the list.
      if (expanded) setExpanded(false);
      else show(null);
    },
    onClose: () => show(null),
  };
  const detailPane =
    open?.kind === "chat" ? (
      <ChatDetail
        key={open.id}
        id={open.id}
        title={list?.chats.find((item) => item.id === open.id)?.title}
        notice={takenOver}
        visible={active}
        {...paneProps}
        onClose={() => {
          closed.current = open.id;
          show(null);
        }}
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
          beside || rail
            ? "detail"
            : single
              ? open
                ? "detail"
                : "list"
              : undefined
        }
      >
        {rail && (
          <div className="flex w-12 flex-none flex-col items-center gap-1 border-r pt-2">
            <IconButton
              ref={expandButton}
              label="Expand Chat list"
              aria-expanded={false}
              aria-controls={listId}
              onClick={toggleList}
            >
              <PanelLeftOpen aria-hidden />
            </IconButton>
            <IconButton label="New Chat" onClick={startNew}>
              <SquarePen aria-hidden />
            </IconButton>
          </div>
        )}
        <ResizablePanelGroup
          orientation="horizontal"
          // The handle is hidden in single mode; left enabled, the panel
          // library would still claim presses near it.
          disabled={single || rail}
        >
          <ResizablePanel id="chat-list" minSize={300} defaultSize={300}>
            {listPane}
          </ResizablePanel>
          <ResizableHandle aria-label="Resize Chat list" />
          <ResizablePanel id="chat-detail" minSize={480} style={PANEL_STYLE}>
            {/* The Chat stays in this one place whether or not a ticket is
                beside it, so its draft and scroll never move. */}
            <TicketNavigation.Provider value={openBeside}>
              <BesideTicket.Provider value={beside}>
                <div
                  className="chat-beside"
                  data-beside={
                    beside ? (stacked ? "stacked" : "split") : undefined
                  }
                >
                  <div ref={setChatContainer} className="chat-beside-chat">
                    {detailPane}
                  </div>
                  {active &&
                    open?.kind === "chat" &&
                    ticketToggleHost &&
                    toggleReference &&
                    createPortal(
                      <button
                        type="button"
                        className="chat-beside-ticket-toggle"
                        data-chat-ticket-toggle=""
                        data-beside-open={beside ? "" : undefined}
                        aria-pressed={Boolean(beside)}
                        onClick={() => {
                          if (beside) {
                            closingBeside.current = true;
                            setBeside(null, "close");
                          } else {
                            openBeside(toggleReference);
                          }
                        }}
                      >
                        <span>
                          {beside ? toggleReference : `Open ${toggleReference}`}
                        </span>
                        {!beside && <ArrowRight aria-hidden="true" />}
                      </button>,
                      ticketToggleHost,
                    )}
                  {beside && active && (
                    <ChatTicketPane
                      reference={beside}
                      chatTitle={
                        list?.chats.find((row) => row.id === openKey)?.title ??
                        "Chat"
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
