import type { PageZoom, PageZoomAction } from "./use-page-zoom";
import "./CommandPalette.css";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { FailureDetails } from "@/components/ui/failure-alert";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useReminderTime } from "@/features/tickets/use-reminder-time";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { searchMatch } from "@/lib/search-match";
import { plainText } from "@/lib/plain-text";
import { matchingPassage } from "./matching-passage";
import { ChatResults, FileResults, PlanResults } from "./PaletteKinds";
import type { Attachment } from "@/lib/api/attachments";
import { documents, type DocumentSummary } from "@/features/documents/api";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { usePlanProgress } from "@/features/plans/plan-progress-read";
import type { PlanCounts } from "@/lib/api/plans";
import { useInboxAttention } from "@/features/tickets/use-inbox-attention";
import {
  workspaceGraphCommand,
  ContextGraphNavigation,
} from "@/features/documents/navigation";
import {
  useLinkedChats,
  useChatRequests,
} from "@/features/chats/chat-contexts";
import { statusLabel } from "@/features/chats/model";
import { statusWord } from "@/lib/statuses";
import { ReminderDateTime } from "@/features/tickets/ReminderDateTime";
import { localValue } from "@/features/tickets/reminder-time";
import { reminderPresets } from "@/features/tickets/reminder-presets";
import { Button } from "@/components/ui/button";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { Bell, Circle, Folder, Layers as PlanIcon, Tag } from "@/lib/icons";
import { type BrowseTicket, type Project } from "@/lib/api/client";
import { useTicketCommands } from "./use-ticket-commands";
import {
  ticketCommandActions,
  type TicketCommandScope,
} from "@/lib/ticket-command-actions";
import { workspaceGraphEnabled } from "@/lib/feature-availability";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
  type ShortcutId,
} from "@/lib/shortcuts";
import { Duplicates } from "@/features/tickets/Duplicates";
import { ConfirmLeaveDuplicate } from "@/features/tickets/ConfirmLeaveDuplicate";
import { useResultCascade } from "./use-result-cascade";
import {
  createContext,
  memo,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandShortcut,
  CommandMatch,
} from "@/components/ui/command";
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "@/components/ui/dialog";
import { Reference } from "@/components/ui/reference";
import { Kbd } from "@/components/ui/kbd";
import { useTicketSearch } from "@/features/tickets/useTicketSearch";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { AgentResults } from "@/features/agents/AgentResults";
import type { GoTo } from "./use-command-keys";

const targets: {
  id: GoTo;
  label: string;
  icon: DesktopIconName;
  key?: ShortcutId;
  alias?: string;
}[] = [
  { id: "today", label: "Today", icon: "Calendar", key: "go-today" },
  { id: "inbox", label: "Inbox", icon: "Inbox", key: "go-inbox" },
  { id: "all", label: "All tickets", icon: "ListTodo", key: "go-all" },
  { id: "ready", label: "Ready", icon: "CircleCheck", key: "go-ready" },
  {
    id: "progress",
    label: "In progress",
    icon: "CirclePlay",
    key: "go-progress",
  },
  { id: "chats", label: "Chats", icon: "MessagesSquare", key: "go-chats" },
  { id: "agents", label: "Agents", icon: "Bot" },
  { id: "automations", label: "Automations", icon: "Workflow" },
  {
    id: "documents",
    label: "Documents",
    icon: "Files",
    key: "go-documents",
  },
  { id: "artifacts", label: "Artifacts", icon: "Box" },
  {
    id: "attachments",
    label: "Files",
    icon: "Paperclip",
    alias: "Attachments",
  },
  {
    id: "whiteboards",
    label: "Whiteboards",
    icon: "Whiteboard",
    key: "go-whiteboards",
  },
  { id: "projects", label: "Projects", icon: "Folder" },
  { id: "plans", label: "Plans", icon: "Layers" },
  { id: "settings", label: "Settings", icon: "Settings", key: "go-settings" },
  { id: "trash", label: "Trash", icon: "Trash2", key: "go-trash" },
];

// Typing changes the highlights without rebuilding every matching command.
const PlanFilter = createContext("");

function PlanName({ name }: { name: string }) {
  return <CommandMatch text={name} query={useContext(PlanFilter)} />;
}

const PlanDestination = memo(function PlanDestination({
  id,
  name,
  counts,
  run,
}: {
  id: string;
  name: string;
  counts: PlanCounts | null | undefined;
  run: (action: () => void) => void;
}) {
  const openPlan = useContext(PlanNavigation);
  return (
    <CommandItem
      value={`plan-${id}`}
      onSelect={() => run(() => openPlan?.(id))}
    >
      <DesktopIcon name="Layers" />
      <span className="min-w-0 flex-1 truncate">
        <PlanName name={name} />
      </span>
      <CommandShortcut>
        Plan
        {counts &&
          ` · ${counts.done} of ${counts.todo + counts.in_progress + counts.in_review + counts.done} done`}
      </CommandShortcut>
    </CommandItem>
  );
});

function TicketLinkedChatItems({
  ticket,
  active,
  matches,
  run,
}: {
  ticket: Pick<BrowseTicket, "id" | "reference">;
  active: boolean;
  matches: (label: string) => boolean;
  run: (action: () => void) => void;
}) {
  const chat = useChatRequests();
  const { list: linkedChats } = useLinkedChats(
    active ? { kind: "ticket", id: ticket.id } : null,
  );
  return (
    <>
      {linkedChats?.chats
        .filter((item) =>
          matches(
            item.sub_agent
              ? `open sub-agent chat ${item.sub_agent.title} ${item.title}`
              : `open chat ${item.title}`,
          ),
        )
        .map((item) => (
          <CommandItem
            key={item.sub_agent ? `${item.id}:${item.sub_agent.id}` : item.id}
            value={
              item.sub_agent
                ? `chat-${item.id}-${item.sub_agent.id}`
                : `chat-${item.id}`
            }
            onSelect={() =>
              run(() =>
                chat.requestChat({
                  kind: "open",
                  chatId: item.id,
                  retention: item.retention,
                  from: ticket.reference,
                  ...(item.sub_agent && {
                    subAgent: item.sub_agent.id,
                  }),
                }),
              )
            }
          >
            <DesktopIcon name="MessagesSquare" />
            <span className="flex-1">
              {item.sub_agent
                ? `Open sub-agent, “${item.sub_agent.title}” in “${item.title}”`
                : `Open its Chat, “${item.title}”`}
            </span>
            <CommandShortcut>{statusLabel(item.status)}</CommandShortcut>
          </CommandItem>
        ))}
    </>
  );
}

function PaletteFailure({
  failures,
  input,
}: {
  failures: { key: string; failure: FailureDescription; retry: () => void }[];
  input: RefObject<HTMLInputElement | null>;
}) {
  // Keep the same source selected as the other lookups settle.
  const [source, setSource] = useState(failures[0]!.key);
  const index = Math.max(
    0,
    failures.findIndex(({ key }) => key === source),
  );
  const { key, failure, retry } = failures[index]!;
  if (source !== key) setSource(key);
  return (
    <div className="ui-palette-failure">
      <Alert
        tone="error"
        size="compact"
        onKeyDown={(event) => event.stopPropagation()}
      >
        <AlertDescription>
          <strong>{failure.title}.</strong> <span>{failure.sentence}</span>
        </AlertDescription>
        {failures.length > 1 && (
          <Button
            variant="ghost"
            size="quiet"
            aria-label={`Next error, ${index + 1} of ${failures.length}`}
            onClick={() =>
              setSource(failures[(index + 1) % failures.length]!.key)
            }
          >
            {index + 1}/{failures.length}
            <DesktopIcon name="ArrowRight" size={14} />
          </Button>
        )}
        {failure.action === "retry" && (
          <Button
            variant="ghost"
            size="quiet"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              retry();
              input.current?.focus({ preventScroll: true });
            }}
          >
            Retry
          </Button>
        )}
        <FailureDetails
          key={key}
          details={failure.details}
          variant="popover"
          small
        />
      </Alert>
    </div>
  );
}

export function CommandPalette({
  pageZoom = null,
  workspaceNotice = null,
  writeUpdate = null,
  memoryTickets = [],
  readyCount = null,
  automationCount = null,
  documentCommands = null,
  attachmentCommands = null,
  inboxCommands = null,
  currentPlan = null,
  workspaceGraphActive = false,
  create,
  createDisabledReason,
  addTicketToToday,
  open,
  onOpenChange,
  go,
  ticket,
  openFile,
  openAgent,
  returnFocus,
  resolveReturnFocus,
  reference,
  initialScope,
  initialTicket,
  projects,
  plans,
  refresh,
}: {
  pageZoom?: PageZoom | null;
  workspaceNotice?: { label: string; run: () => void } | null;
  writeUpdate?: (() => void) | null;
  memoryTickets?: BrowseTicket[];
  readyCount?: number | null;
  automationCount?: number | null;
  inboxCommands?:
    | {
        id: ShortcutId;
        label: string;
        disabledReason: string | null;
        run: () => void;
      }[]
    | null;
  attachmentCommands?: Record<
    "search" | "add" | "open" | "more" | "back",
    (() => void) | null
  > | null;
  documentCommands?: {
    search: () => void;
    pin: (() => void) | null;
    pinned: boolean;
  } | null;
  currentPlan?: string | null;
  workspaceGraphActive?: boolean;
  create: (kind: "ticket" | "capture" | "chat" | "plan") => void;
  createDisabledReason: string | null;
  addTicketToToday?: (reference: string) => void;
  initialTicket: BrowseTicket | null;
  reference: string | null;
  initialScope: TicketCommandScope | null;
  projects: Project[];
  plans: { id: string; name: string; archived: boolean }[];
  refresh: () => Promise<void>;
  returnFocus: RefObject<HTMLElement | null>;
  resolveReturnFocus?: () => HTMLElement | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  go: (target: GoTo) => void;
  /** Jump to a ticket; `trashed` tells where it lives. */
  ticket: (reference: string, trashed: boolean) => void;
  /** Open a stored file in Files. */
  openFile: (file: Attachment) => void;
  /** Open a saved Agent's Chat. */
  openAgent?: ((agentId: string) => void) | undefined;
}) {
  const navigateSettings = useContext(SettingsNavigation);
  const openGraph = useContext(ContextGraphNavigation);
  const openDocument = useContext(DocumentNavigation);
  const attention = useInboxAttention();
  const [recentDocuments, setRecentDocuments] = useState<DocumentSummary[]>([]);
  const [foundDocuments, setFoundDocuments] = useState<{
    query: string;
    items: DocumentSummary[];
  }>({ query: "", items: [] });
  const [recentFailure, setRecentFailure] = useState<FailureDescription | null>(
    null,
  );
  const [documentFailure, setDocumentFailure] = useState<{
    query: string;
    failure: FailureDescription;
  } | null>(null);
  const [recentAttempt, setRecentAttempt] = useState(0);
  const [documentAttempt, setDocumentAttempt] = useState(0);
  // Radix keeps the last visible rows mounted until the exit animation ends.
  const [phase, setPhase] = useState<"open" | "closing" | "closed">(
    open ? "open" : "closed",
  );
  const planProgress = usePlanProgress(open || phase !== "closed" ? plans : []);
  const [query, setQuery] = useState("");
  const [custom, setCustom] = useState(false);
  const [draft, setDraft] = useState("");
  const [occurrence, setOccurrence] = useState("");
  const time = useReminderTime(draft, occurrence);
  const instants = time.instants;
  const input = useRef<HTMLInputElement>(null);
  const resultList = useRef<HTMLDivElement>(null);
  useResultCascade(resultList, query !== "");
  const [scope, setScope] = useState<TicketCommandScope | null>(null);
  const commandsOnly = query.trimStart().startsWith(">");
  const filter = commandsOnly ? query.trimStart().slice(1).trim() : query;
  const referencesOnly = !commandsOnly && /^t-/i.test(query.trimStart());
  const matches = (label: string) =>
    !referencesOnly && searchMatch(label, filter) !== null;
  useEffect(() => {
    if (!open) return;
    let active = true;
    void documents.recent(0).then(
      (items) => {
        if (active) {
          setRecentDocuments(items);
          setRecentFailure(null);
        }
      },
      (reason: unknown) => {
        if (active)
          setRecentFailure(describeFailure(reason, "load recent Documents"));
      },
    );
    return () => {
      active = false;
    };
  }, [open, recentAttempt]);
  useEffect(() => {
    if (!open || commandsOnly || referencesOnly || !query.trim()) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void documents.search(query.trim(), null, 0).then(
        (items) => {
          if (active) {
            setFoundDocuments({ query, items });
            setDocumentFailure(null);
          }
        },
        (reason: unknown) => {
          if (active)
            setDocumentFailure({
              query,
              failure: describeFailure(reason, "search Documents"),
            });
        },
      );
    }, 150);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [open, commandsOnly, referencesOnly, query, documentAttempt]);
  const actions = useTicketCommands({
    reference,
    initialTicket,
    open,
    scope,
    query: scope ? query : "",
    projects,
    plans,
    close: () => onOpenChange(false),
    refresh,
  });
  const icons = {
    Status: Circle,
    Project: Folder,
    Plan: PlanIcon,
    Tags: Tag,
    Reminder: Bell,
  };
  const drill = (next: TicketCommandScope) => {
    setCustom(false);
    setHighlight(undefined);
    setScope(next);
    setQuery("");
  };
  function choose(value: string) {
    if (scope === "Reminder" && value === "custom") {
      setCustom(true);
      setDraft(
        localValue(
          actions.due
            ? new Date(actions.due)
            : reminderPresets(new Date()).find((p) => p.key === "tomorrow")!.at,
        ),
      );
      setOccurrence("");
      return;
    }
    void actions.apply(value);
  }
  const [highlight, setHighlight] = useState<string | undefined>();
  if (open !== (phase === "open")) {
    setPhase(open ? "open" : "closing");
    if (open) {
      setHighlight(undefined);
      setQuery("");
      setScope(initialScope);
      setCustom(false);
    }
  }
  const navigated = useRef<"main" | "new-chat" | null>(null);
  useEffect(() => {
    if (!open) return;
    navigated.current = null;
    // A fast reopen can reuse the mounted dialog, so Radix skips its mount autofocus.
    queueMicrotask(() => {
      const field = input.current;
      if (field?.closest('[data-slot="dialog-content"][data-state="open"]'))
        field.focus({ preventScroll: true });
    });
  }, [open]);
  const search = useTicketSearch(
    query,
    open && !commandsOnly && !scope,
    () => true,
  );
  const [fileFailure, setFileFailure] = useState<{
    query: string;
    failure: FailureDescription;
  } | null>(null);
  const [fileAttempt, setFileAttempt] = useState(0);
  const planFailure =
    !scope && !commandsOnly && !referencesOnly && planProgress.failure;
  const lookupFailures =
    !scope && !commandsOnly
      ? [
          ...(search.failure
            ? [{ key: "tickets", failure: search.failure, retry: search.retry }]
            : []),
          ...(planFailure
            ? [
                {
                  key: "plan-progress",
                  failure: planFailure,
                  retry: planProgress.retry,
                },
              ]
            : []),
          ...(!referencesOnly && recentFailure
            ? [
                {
                  key: "recent",
                  failure: recentFailure,
                  retry: () => setRecentAttempt((count) => count + 1),
                },
              ]
            : []),
          ...(!referencesOnly && documentFailure?.query === query
            ? [
                {
                  key: "documents",
                  failure: documentFailure.failure,
                  retry: () => setDocumentAttempt((count) => count + 1),
                },
              ]
            : []),
          ...(!referencesOnly && fileFailure?.query === query
            ? [
                {
                  key: "files",
                  failure: fileFailure.failure,
                  retry: () => setFileAttempt((count) => count + 1),
                },
              ]
            : []),
        ]
      : [];
  const ticketResults = useMemo(() => {
    const lowered = query.trim().toLowerCase();
    const seen = new Set(search.results.map((result) => result.id));
    const combined = [
      ...search.results,
      ...memoryTickets.filter(
        (item) =>
          !item.trashed &&
          !seen.has(item.id) &&
          (referencesOnly
            ? item.reference.toLowerCase().includes(lowered)
            : searchMatch(`${item.reference} ${item.title}`, query) !== null),
      ),
    ];
    const filtered = referencesOnly
      ? combined.filter((item) =>
          item.reference.toLowerCase().includes(lowered),
        )
      : combined;
    return [...new Map(filtered.map((item) => [item.id, item])).values()].slice(
      0,
      8,
    );
  }, [search.results, memoryTickets, referencesOnly, query]);
  const documentResults = useMemo(() => {
    const matchedDocuments =
      foundDocuments.query === query ? foundDocuments.items : [];
    const seen = new Set(matchedDocuments.map((document) => document.id));
    return [
      ...matchedDocuments,
      ...recentDocuments.filter(
        (item) =>
          !seen.has(item.id) && searchMatch(item.heading, query) !== null,
      ),
    ].slice(0, 8);
  }, [foundDocuments, query, recentDocuments]);
  const run = useCallback(
    (action: () => void, focus: "main" | "new-chat" = "main") => {
      navigated.current = focus;
      onOpenChange(false);
      action();
    },
    [onOpenChange],
  );
  function drillBack() {
    setCustom(false);
    setScope(null);
    clearQuery();
  }
  function clearQuery() {
    setQuery("");
    setHighlight(undefined);
    input.current?.focus({ preventScroll: true });
  }
  return (
    <>
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent
          size="palette"
          returnFocus={returnFocus}
          {...(resolveReturnFocus && { resolveReturnFocus })}
          variant="flush"
          showCloseButton={false}
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            navigated.current = null;
            setHighlight(undefined);
            setQuery("");
            setScope(initialScope);
            setCustom(false);
            input.current?.focus();
          }}
          onCloseAutoFocus={(event) => {
            setPhase((state) => (state === "closing" ? "closed" : state));
            if (navigated.current) {
              event.preventDefault();
              // A create command can open a dialog that owns its own focus.
              if (
                document.querySelector(
                  '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]',
                )
              )
                return;
              const main = document.getElementById("main-content");
              if (navigated.current === "new-chat") {
                if (
                  document.activeElement !== main &&
                  preserveNewerFocus(event)
                )
                  return;
                // The palette traps focus until closing, after New Chat's
                // composer has already attempted to take it.
                const composer = main?.querySelector<HTMLTextAreaElement>(
                  ".chat-new-composer textarea",
                );
                if (composer && !composer.closest("[hidden], [inert]")) {
                  composer.focus({ preventScroll: true });
                  return;
                }
              }
              main?.focus();
            }
          }}
          onEscapeKeyDown={(event) => {
            if (event.isComposing || event.repeat || event.keyCode === 229) {
              event.preventDefault();
              return;
            }
            if (custom) {
              event.preventDefault();
              setCustom(false);
              input.current?.focus({ preventScroll: true });
            } else if (query) {
              event.preventDefault();
              clearQuery();
            } else if (scope && initialScope === null) {
              event.preventDefault();
              drillBack();
            }
          }}
        >
          <DialogTitle className="sr-only">Go anywhere</DialogTitle>
          <DialogDescription className="sr-only">
            Find a Ticket, open a view or run an action.
          </DialogDescription>
          <Command
            variant="palette"
            label="Search tickets and destinations"
            shouldFilter={false}
            {...(scope && {
              value:
                highlight ??
                ((actions.options.find((option) => option.selected)?.value ??
                  actions.options[0]?.value) ||
                  "none"),
            })}
            onValueChange={setHighlight}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.repeat || custom)
                return;
              if (scope && !custom) {
                if (event.key === "Backspace" && !query) {
                  event.preventDefault();
                  drillBack();
                }
                if (
                  !event.metaKey &&
                  !event.ctrlKey &&
                  !event.altKey &&
                  /^[1-9]$/.test(event.key)
                ) {
                  const option = actions.options[Number(event.key) - 1];
                  if (option) {
                    event.preventDefault();
                    choose(option.value);
                  }
                }
              } else if (actions.ticket) {
                const action = !query
                  ? ticketCommandActions.find((action) =>
                      matchesShortcut(event.nativeEvent, action.shortcut),
                    )
                  : undefined;
                if (action) {
                  event.preventDefault();
                  drill(action.scope);
                }
                if (event.key === "Tab" || event.key === "ArrowRight") {
                  const selected = event.currentTarget
                    .querySelector('[aria-selected="true"]')
                    ?.getAttribute("data-value");
                  const selectedAction = ticketCommandActions.find(
                    (action) => action.scope === selected,
                  );
                  if (selectedAction) {
                    event.preventDefault();
                    drill(selectedAction.scope);
                  }
                }
              }
            }}
          >
            <CommandInput
              escapeHint
              className="min-w-0"
              trailing={
                query &&
                !custom && (
                  <IconButton
                    type="button"
                    label="Clear search"
                    size="icon-xs"
                    onClick={clearQuery}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") event.stopPropagation();
                    }}
                  >
                    <DesktopIcon name="X" size={16} />
                  </IconButton>
                )
              }
              scope={
                scope && actions.ticket ? (
                  <span className="ui-palette-scope">
                    <span aria-hidden="true">
                      <Reference>{actions.ticket.reference}</Reference>{" "}
                      {scope === "Status" ? "Change status" : scope}
                    </span>
                    <span className="sr-only" role="status">
                      {scope} of {actions.ticket.reference}
                    </span>
                  </span>
                ) : undefined
              }
              ref={input}
              value={query}
              onValueChange={setQuery}
              aria-label="Search tickets and destinations"
              placeholder={
                scope
                  ? `Search ${scope.toLowerCase()}…`
                  : "Search tickets, Documents and actions"
              }
            />
            {custom && actions.ticket && (
              <div
                className="ui-palette-custom"
                onKeyDown={(event) => event.stopPropagation()}
              >
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => setCustom(false)}
                >
                  Back to reminders
                </Button>
                <ReminderDateTime
                  reference={actions.ticket.reference}
                  draft={draft}
                  occurrence={occurrence}
                  pending={actions.pending || actions.blocked}
                  past={time.past}
                  onDraft={(value) => {
                    setDraft(value);
                    setOccurrence("");
                  }}
                  onOccurrence={setOccurrence}
                />
                <Button
                  size="sm"
                  disabled={
                    actions.pending ||
                    actions.blocked ||
                    time.past ||
                    instants.length === 0 ||
                    (instants.length > 1 && !occurrence)
                  }
                  onClick={() => {
                    const selected = time.selectForSubmit();
                    if (selected) void actions.apply("custom", false, selected);
                  }}
                >
                  Set reminder
                </Button>
              </div>
            )}
            <CommandList
              ref={resultList}
              hidden={custom}
              className="[&_[cmdk-group]:not(:has([cmdk-item]))]:hidden"
            >
              {scope &&
                (scope === "Project"
                  ? [
                      {
                        options: actions.options.filter(
                          (option) => !option.group && option.value,
                        ),
                      },
                      {
                        heading: "Archived",
                        options: actions.options.filter(
                          (option) => option.group,
                        ),
                      },
                      {
                        options: actions.options.filter(
                          (option) => !option.value,
                        ),
                      },
                    ]
                  : scope === "Tags" || scope === "Status"
                    ? actions.optionGroups
                    : [{ heading: undefined, options: actions.options }]
                )
                  .filter(({ options }) => options.length > 0)
                  .map(({ heading, options }, groupIndex) => (
                    <CommandGroup
                      key={groupIndex}
                      {...(heading && { heading })}
                      {...(options[0]?.groupId && {
                        value: options[0].groupId,
                      })}
                    >
                      {options.map((option) => {
                        const index = actions.options.indexOf(option);
                        return (
                          <CommandItem
                            key={option.value || "none"}
                            aria-label={option.label}
                            aria-keyshortcuts={
                              index < 9 && option.value !== "Duplicate"
                                ? String(index + 1)
                                : undefined
                            }
                            value={option.value || "none"}
                            disabled={
                              actions.blocked ||
                              actions.pending ||
                              !!option.disabled
                            }
                            onSelect={() => choose(option.value)}
                          >
                            {option.status ? (
                              <StatusIcon
                                status={option.status.kind}
                                decorative
                              />
                            ) : option.change ? (
                              <TagChoiceIcon
                                size="picker"
                                color={option.color ?? "neutral"}
                                icon={option.artwork ?? null}
                                empty={
                                  option.change.kind === "group" &&
                                  option.change.next === null
                                }
                              />
                            ) : (
                              <span className="size-4" />
                            )}
                            <span className="flex-1">{option.label}</span>
                            <CommandShortcut aria-hidden="true">
                              <span className="flex items-center gap-2">
                                {option.selected && (
                                  <DesktopIcon name="Check" />
                                )}
                                {index < 9 &&
                                  option.value !== "Duplicate" &&
                                  index + 1}
                              </span>
                            </CommandShortcut>
                          </CommandItem>
                        );
                      })}
                    </CommandGroup>
                  ))}
              {!scope && actions.ticket && (
                <CommandGroup
                  heading={`${actions.ticket.reference} · ${actions.ticket.title}`}
                >
                  {ticketCommandActions
                    .filter((action) => matches(action.label))
                    .map((action) => {
                      const Icon = icons[action.scope];
                      const value =
                        action.scope === "Status"
                          ? actions.ticket && statusWord(actions.ticket)
                          : action.scope === "Plan"
                            ? plans.find(
                                (p) => p.id === actions.ticket?.plan_id,
                              )?.name
                            : action.scope === "Project"
                              ? projects.find(
                                  (p) => p.id === actions.ticket?.project_id,
                                )?.name
                              : undefined;
                      return (
                        <CommandItem
                          key={action.scope}
                          value={action.scope}
                          shortcutId={action.shortcut}
                          disabled={actions.blocked}
                          onSelect={() => drill(action.scope)}
                        >
                          {action.scope === "Status" ? (
                            <StatusIcon
                              status={actions.ticket!.status}
                              decorative
                            />
                          ) : (
                            <Icon aria-hidden="true" />
                          )}
                          <span className="flex-1">
                            <CommandMatch text={action.label} query={filter} />
                          </span>
                          <CommandShortcut>
                            {value && `${value} · `}
                            <span aria-hidden="true">
                              {shortcutLabel(action.shortcut)}
                            </span>
                          </CommandShortcut>
                        </CommandItem>
                      );
                    })}
                  {writeUpdate &&
                    filter.trim() &&
                    matches("Write an update") && (
                      <CommandItem
                        value="ticket-update"
                        shortcutId="ticket-update"
                        onSelect={() =>
                          run(() => requestAnimationFrame(writeUpdate))
                        }
                      >
                        <DesktopIcon name="SquarePen" />
                        <span className="flex-1">
                          <CommandMatch text="Write an update" query={filter} />
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel("ticket-update")}
                        </CommandShortcut>
                      </CommandItem>
                    )}
                  {(open || phase !== "closed") && (
                    <TicketLinkedChatItems
                      ticket={actions.ticket}
                      active={open}
                      matches={matches}
                      run={run}
                    />
                  )}
                  {addTicketToToday &&
                    !createDisabledReason &&
                    matches("Add to Today") && (
                      <CommandItem
                        value="add-to-today"
                        shortcutId="ticket-add-today"
                        onSelect={() =>
                          run(() => addTicketToToday(actions.ticket!.reference))
                        }
                      >
                        <DesktopIcon name="Calendar" />
                        <span className="flex-1">
                          <CommandMatch text="Add to Today" query={filter} />
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel("ticket-add-today")}
                        </CommandShortcut>
                      </CommandItem>
                    )}
                  {matches("copy reference") && (
                    <CommandItem
                      value="copy-reference"
                      shortcutId="ticket-copy-reference"
                      onSelect={() => {
                        void navigator.clipboard.writeText(
                          actions.ticket!.reference,
                        );
                        onOpenChange(false);
                      }}
                    >
                      <DesktopIcon name="Copy" />
                      <span className="flex-1">Copy reference</span>
                      <CommandShortcut aria-hidden="true">
                        {shortcutLabel("ticket-copy-reference")}
                      </CommandShortcut>
                    </CommandItem>
                  )}
                </CommandGroup>
              )}
              {!scope &&
                !commandsOnly &&
                query.trim() &&
                ticketResults.length > 0 && (
                  <CommandGroup heading="Tickets">
                    {ticketResults.map((result) => {
                      // Said, not shown: what tells two equal titles apart.
                      const context = [
                        result.status,
                        projects.find(
                          (project) => project.id === result.project_id,
                        )?.name,
                        plans.find((plan) => plan.id === result.plan_id)?.name,
                      ]
                        .filter(Boolean)
                        .join(" · ");
                      // The words around a match, when the title does not show it.
                      const passage =
                        !result.title
                          .toLowerCase()
                          .includes(query.trim().toLowerCase()) &&
                        "body" in result &&
                        result.body &&
                        matchingPassage(plainText(result.body), query);
                      return (
                        <CommandItem
                          key={result.reference}
                          value={result.reference}
                          onSelect={() =>
                            run(() => ticket(result.reference, result.trashed))
                          }
                        >
                          <StatusIcon status={result.status} decorative />
                          <Reference>
                            <CommandMatch
                              text={result.reference}
                              query={query}
                            />
                          </Reference>
                          <span className="min-w-0 flex-1 truncate">
                            <CommandMatch text={result.title} query={query} />
                            <span className="sr-only"> {context} </span>
                            {passage && (
                              <small className="ui-palette-passage">
                                <CommandMatch text={passage} query={query} />
                              </small>
                            )}
                          </span>
                        </CommandItem>
                      );
                    })}
                  </CommandGroup>
                )}
              {!scope && !commandsOnly && !referencesOnly && query.trim() && (
                <PlanResults
                  plans={plans}
                  counts={planProgress.value}
                  query={query}
                  run={run}
                />
              )}
              {!scope &&
                !commandsOnly &&
                !referencesOnly &&
                query.trim() &&
                documentResults.length > 0 && (
                  <CommandGroup heading="Documents">
                    {documentResults.map((document) => {
                      const context = [
                        document.instruction_project?.name,
                        document.plans?.[0]?.name,
                        document.origin_ticket ??
                          document.tickets?.[0]?.reference,
                      ]
                        .filter(Boolean)
                        .join(" · ");
                      // The words around a match, when the heading does not
                      // show it.
                      const passage = (document.heading || "Untitled")
                        .toLowerCase()
                        .includes(query.trim().toLowerCase())
                        ? ""
                        : document.snippet;
                      return (
                        <CommandItem
                          key={document.id}
                          value={`document-${document.id}`}
                          onSelect={() =>
                            run(() => openDocument?.(document.id))
                          }
                        >
                          <DesktopIcon name="Files" />
                          <span className="min-w-0 flex-1 truncate">
                            <CommandMatch
                              text={document.heading || "Untitled"}
                              query={query}
                            />
                            {context && (
                              <span className="sr-only"> {context} </span>
                            )}
                            {passage && (
                              <small className="ui-palette-passage">
                                <CommandMatch text={passage} query={query} />
                              </small>
                            )}
                          </span>
                          <CommandShortcut>Document</CommandShortcut>
                        </CommandItem>
                      );
                    })}
                  </CommandGroup>
                )}
              {!scope && !commandsOnly && !referencesOnly && query.trim() && (
                <>
                  {openAgent && (
                    <AgentResults
                      query={query}
                      onOpen={(id) => run(() => openAgent(id))}
                    />
                  )}
                  <ChatResults query={query} run={run} />
                  <FileResults
                    query={query}
                    attempt={fileAttempt}
                    onFailure={setFileFailure}
                    openFile={(file) => run(() => openFile(file))}
                  />
                </>
              )}
              {!scope && documentCommands && (
                <CommandGroup heading="Documents actions">
                  {matches("Search this Documents list") && (
                    <CommandItem
                      value="documents-search"
                      shortcutId="documents-search"
                      onSelect={() =>
                        run(() =>
                          requestAnimationFrame(documentCommands.search),
                        )
                      }
                    >
                      <DesktopIcon name="FileText" />
                      <span className="flex-1">
                        <CommandMatch
                          text="Search this Documents list"
                          query={filter}
                        />
                      </span>
                      <CommandShortcut aria-hidden="true">
                        {shortcutLabel("documents-search")}
                      </CommandShortcut>
                    </CommandItem>
                  )}
                  {matches("Pin or unpin the focused Document") && (
                    <CommandItem
                      value="documents-pin"
                      shortcutId="documents-pin"
                      disabled={!documentCommands.pin}
                      onSelect={() =>
                        run(() =>
                          requestAnimationFrame(() => documentCommands.pin?.()),
                        )
                      }
                    >
                      <DesktopIcon name="FileText" />
                      <span className="flex-1">
                        {documentCommands.pinned ? "Unpin" : "Pin"} the focused
                        Document
                      </span>
                      <CommandShortcut aria-hidden="true">
                        {shortcutLabel("documents-pin")}
                      </CommandShortcut>
                    </CommandItem>
                  )}
                </CommandGroup>
              )}
              {!scope && inboxCommands && (
                <CommandGroup heading="Inbox actions">
                  {inboxCommands
                    .filter((command) => matches(command.label))
                    .map((command) => (
                      <CommandItem
                        key={command.id}
                        value={command.id}
                        shortcutId={command.id}
                        disabled={!!command.disabledReason}
                        onSelect={() =>
                          run(() => requestAnimationFrame(command.run))
                        }
                      >
                        <DesktopIcon name="Inbox" />
                        <span className="flex-1">
                          <CommandMatch text={command.label} query={filter} />
                          {command.disabledReason && (
                            <span> · {command.disabledReason}</span>
                          )}
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel(command.id)}
                        </CommandShortcut>
                      </CommandItem>
                    ))}
                </CommandGroup>
              )}
              {!scope && attachmentCommands && (
                <CommandGroup heading="Files actions">
                  {(
                    [
                      {
                        id: "attachments-search",
                        label: "Search files",
                        run: attachmentCommands.search,
                      },
                      {
                        id: "attachments-add",
                        label: "Add files",
                        run: attachmentCommands.add,
                      },
                      {
                        id: "attachments-open",
                        label: "Open file",
                        run: attachmentCommands.open,
                      },
                      {
                        id: "attachments-more",
                        label: "More file actions",
                        run: attachmentCommands.more,
                      },
                      {
                        id: "attachments-back",
                        label: "Back to Files",
                        alias: "Back to Attachments",
                        run: attachmentCommands.back,
                      },
                    ] as const
                  )
                    .filter(
                      (command) =>
                        matches(command.label) ||
                        ("alias" in command && matches(command.alias)),
                    )
                    .map((command) => (
                      <CommandItem
                        key={command.id}
                        value={command.id}
                        shortcutId={command.id}
                        disabled={!command.run}
                        onSelect={() =>
                          run(() =>
                            requestAnimationFrame(() => command.run?.()),
                          )
                        }
                      >
                        <DesktopIcon name="Files" />
                        <span className="flex-1">
                          <CommandMatch text={command.label} query={filter} />
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel(command.id)}
                        </CommandShortcut>
                      </CommandItem>
                    ))}
                </CommandGroup>
              )}
              {!scope && workspaceGraphActive && (
                <CommandGroup heading="Workspace graph">
                  {(
                    [
                      {
                        id: "workspace-graph-filter",
                        label: "Filter the Workspace graph",
                        command: "filter",
                      },
                      {
                        id: "workspace-graph-view",
                        label: "Switch Graph / List",
                        command: "view",
                      },
                    ] as const
                  )
                    .filter((item) => matches(item.label))
                    .map((item) => (
                      <CommandItem
                        key={item.id}
                        value={item.id}
                        shortcutId={item.id}
                        onSelect={() =>
                          run(() => workspaceGraphCommand(item.command))
                        }
                      >
                        <span className="flex-1">
                          <CommandMatch text={item.label} query={filter} />
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel(item.id)}
                        </CommandShortcut>
                      </CommandItem>
                    ))}
                </CommandGroup>
              )}
              {!scope &&
                workspaceGraphEnabled &&
                currentPlan &&
                openGraph &&
                matches("open the full graph") && (
                  <CommandGroup heading="Plan">
                    <CommandItem
                      value="plan-full-graph"
                      shortcutId="flow-full-graph"
                      onSelect={() =>
                        run(() =>
                          openGraph(currentPlan, {
                            workspacePlan: currentPlan,
                          }),
                        )
                      }
                    >
                      <DesktopIcon name="Layers" />
                      <span className="flex-1">Open the full graph</span>
                      <CommandShortcut aria-hidden="true">
                        {shortcutLabel("flow-full-graph")}
                      </CommandShortcut>
                    </CommandItem>
                  </CommandGroup>
                )}
              {!scope && workspaceNotice && matches(workspaceNotice.label) && (
                <CommandGroup heading="Workspace">
                  <CommandItem
                    value="workspace-notice"
                    onSelect={() =>
                      run(() => requestAnimationFrame(workspaceNotice.run))
                    }
                  >
                    <span className="flex-1">{workspaceNotice.label}</span>
                  </CommandItem>
                </CommandGroup>
              )}
              {!scope && (
                <CommandGroup heading="Go to">
                  {targets
                    .filter(
                      (target) =>
                        matches(target.label) ||
                        matches("Go to " + target.label) ||
                        (target.alias && matches(target.alias)),
                    )
                    .map((target) => {
                      return (
                        <CommandItem
                          key={target.id}
                          value={target.id}
                          shortcutId={target.key}
                          aria-label={
                            target.id === "automations" && automationCount
                              ? `Automations, ${automationCount} ${automationCount === 1 ? "run needs" : "runs need"} you`
                              : undefined
                          }
                          onSelect={() => run(() => go(target.id))}
                        >
                          <DesktopIcon name={target.icon} />
                          <span className="flex-1">
                            <CommandMatch text={target.label} query={filter} />
                          </span>
                          {target.id === "automations" &&
                            automationCount !== null &&
                            automationCount > 0 && (
                              <CommandShortcut>
                                {automationCount}{" "}
                                {automationCount === 1
                                  ? "run needs"
                                  : "runs need"}{" "}
                                you
                              </CommandShortcut>
                            )}
                          {target.id === "inbox" &&
                            attention &&
                            !attention.loading && (
                              <CommandShortcut>
                                {attention.needsCount} need you
                              </CommandShortcut>
                            )}
                          {target.id === "ready" && readyCount !== null && (
                            <CommandShortcut>
                              {readyCount} tickets
                            </CommandShortcut>
                          )}
                          {target.key && (
                            <CommandShortcut aria-hidden="true">
                              {shortcutLabel(target.key)}
                            </CommandShortcut>
                          )}
                        </CommandItem>
                      );
                    })}
                  {(
                    [
                      {
                        id: "go-agent-skills",
                        section: "agent-skills",
                        label: "Agent skills",
                        icon: "Bot",
                      },
                      {
                        id: "go-sync",
                        section: "workspace-sync",
                        label: "Workspace sync",
                        icon: "RefreshCw",
                      },
                    ] as const
                  )
                    .filter((target) => matches(target.label))
                    .map((target) => (
                      <CommandItem
                        key={target.id}
                        value={target.id}
                        shortcutId={target.id}
                        disabled={!navigateSettings}
                        onSelect={() =>
                          run(() => navigateSettings?.(target.section))
                        }
                      >
                        <DesktopIcon name={target.icon} />
                        <span className="flex-1">
                          <CommandMatch text={target.label} query={filter} />
                        </span>
                        <CommandShortcut aria-hidden="true">
                          {shortcutLabel(target.id)}
                        </CommandShortcut>
                      </CommandItem>
                    ))}
                  <PlanFilter.Provider value={filter}>
                    {plans
                      .filter(
                        (plan) =>
                          !commandsOnly && !plan.archived && matches(plan.name),
                      )
                      .map((plan) => (
                        <PlanDestination
                          key={plan.id}
                          id={plan.id}
                          name={plan.name}
                          counts={planProgress.value(plan.id)}
                          run={run}
                        />
                      ))}
                  </PlanFilter.Provider>
                </CommandGroup>
              )}
              {!scope && (
                <CommandGroup heading="Create">
                  {(
                    [
                      {
                        id: "ticket",
                        label: "New ticket",
                        icon: "SquarePen",
                        key: "new-ticket",
                      },
                      {
                        id: "capture",
                        label: "New Document",
                        icon: "NotebookPen",
                        key: "capture",
                      },
                      {
                        id: "chat",
                        label: "New Chat",
                        icon: "MessageSquarePlus",
                      },
                      {
                        id: "plan",
                        label: "New Plan",
                        icon: "Layers",
                        key: "new-plan",
                      },
                    ] as const
                  )
                    .filter((item) => matches(item.label))
                    .map((item) => (
                      <CommandItem
                        key={item.id}
                        value={`create-${item.id}`}
                        shortcutId={
                          !createDisabledReason && "key" in item
                            ? item.key
                            : undefined
                        }
                        disabled={!!createDisabledReason}
                        onSelect={() =>
                          run(
                            () => create(item.id),
                            item.id === "chat" ? "new-chat" : "main",
                          )
                        }
                      >
                        <DesktopIcon name={item.icon} />
                        <span className="flex-1">
                          <CommandMatch text={item.label} query={filter} />
                        </span>
                        {createDisabledReason ? (
                          <CommandShortcut>
                            {createDisabledReason}
                          </CommandShortcut>
                        ) : "key" in item ? (
                          <CommandShortcut aria-hidden="true">
                            {shortcutLabel(item.key)}
                          </CommandShortcut>
                        ) : null}
                      </CommandItem>
                    ))}
                </CommandGroup>
              )}
              {!scope && pageZoom && (
                <CommandGroup heading="View">
                  {(
                    [
                      { id: "page-zoom-in", label: "Zoom in", icon: "ZoomIn" },
                      {
                        id: "page-zoom-out",
                        label: "Zoom out",
                        icon: "ZoomOut",
                      },
                      {
                        id: "page-zoom-reset",
                        label: "Reset zoom",
                        icon: "RotateCcw",
                      },
                    ] satisfies {
                      id: PageZoomAction;
                      label: string;
                      icon: DesktopIconName;
                    }[]
                  )
                    .filter((item) => matches(item.label))
                    .map((item) => (
                      <CommandItem
                        key={item.id}
                        value={item.id}
                        aria-keyshortcuts={ariaKeyShortcuts(item.id)}
                        onSelect={() => {
                          onOpenChange(false);
                          pageZoom.run(item.id);
                        }}
                      >
                        <DesktopIcon name={item.icon} />
                        <span className="flex-1">
                          <CommandMatch text={item.label} query={filter} />
                        </span>
                        <CommandShortcut>
                          {pageZoom.pending
                            ? "Changing…"
                            : `${pageZoom.percent}%`}
                          <span aria-hidden="true">
                            {" "}
                            · {shortcutLabel(item.id)}
                          </span>
                        </CommandShortcut>
                      </CommandItem>
                    ))}
                </CommandGroup>
              )}
              <CommandEmpty>
                {actions.projectHint ? (
                  <span>
                    No matches
                    <span className="block text-xs">{actions.projectHint}</span>
                  </span>
                ) : lookupFailures.some(
                    ({ key }) => key !== "plan-progress",
                  ) ? (
                  "Some results couldn't be loaded."
                ) : (
                  actions.error || "No tickets or destinations found."
                )}
              </CommandEmpty>
            </CommandList>
            {lookupFailures.length > 0 && (
              <PaletteFailure failures={lookupFailures} input={input} />
            )}
            <div className="ui-palette-footer">
              {actions.error ? (
                <>
                  <span role="alert">{actions.error}</span>
                  {actions.retry && (
                    <Button
                      variant="link"
                      size="xs"
                      disabled={actions.pending || actions.blocked}
                      onClick={actions.retry}
                    >
                      Retry
                    </Button>
                  )}
                </>
              ) : scope ? (
                <>
                  <span>
                    <Kbd>↵</Kbd> {scope === "Status" ? "Set status" : "Apply"}
                  </span>
                  <span>
                    <Kbd>⌫</Kbd> Back to actions
                  </span>
                </>
              ) : (
                <>
                  <span>
                    <Kbd>↑↓</Kbd> Move
                  </span>
                  <span>
                    <Kbd>↵</Kbd> Run
                  </span>
                  <span>
                    <Kbd>⇥</Kbd> More actions
                  </span>
                  <span className="ml-auto">
                    Type T- for a reference, &gt; for commands
                  </span>
                </>
              )}
            </div>
          </Command>
        </DialogContent>
      </Dialog>
      {actions.duplicate && actions.ticket && (
        <Duplicates
          ticket={actions.ticket}
          refresh={refresh}
          open
          onOpenChange={actions.setDuplicate}
          applyOutcome={actions.applyDuplicateOutcome}
          title={`Mark ${actions.ticket.reference} as a duplicate`}
          description="Choose the canonical ticket and review what points at this ticket."
          returnFocus={returnFocus}
        />
      )}
      <ConfirmLeaveDuplicate
        canonical={actions.ticket?.duplicate_of ?? ""}
        status={actions.leaving}
        name={actions.leavingName}
        returnFocus={returnFocus}
        onCancel={() => actions.setLeaving(null)}
        onConfirm={(status) => {
          actions.setLeaving(null);
          void actions.apply(status, true);
        }}
      />
    </>
  );
}
