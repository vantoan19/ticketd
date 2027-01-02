import { ChatSavedArtifacts } from "@/features/artifacts/chat/ChatSavedArtifacts";
import "@/features/chats/chats.css";
import {
  memo,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";
import { useSteady } from "@/lib/steady";
import {
  ChevronDown,
  Circle,
  File,
  FileDiff,
  FileText,
  Folder,
  FolderX,
  GitBranch,
  Image,
  Layers,
  X,
} from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { Reference } from "@/components/ui/reference";
import { Sheet, SheetContent, SheetTitle } from "@/components/ui/sheet";
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { describeFailure } from "@/lib/api/describe-failure";
import { cardWorkspace } from "@/features/attachments/card-preview";
import {
  ChangedFileRows,
  FolderRows,
  LinkChipRows,
} from "@/features/chats/chat-menus";
import {
  linkedRecordMarkdown,
  useChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import {
  ChatArtifactInspector,
  type BesideTicketProps,
} from "@/features/chats/ChatArtifactInspector";
import type { InspectorComposerBridgeStore } from "@/features/chats/ChatFloatingComposer";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useChatGitStatus } from "@/features/chats/chat-git";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import "./chat-git.css";
import {
  isArchivedProjectRecord,
  useChatClient,
  type ChangedFile,
  type ChatSnapshot,
  type LinkedRecord,
  type SubAgentLinkedTicket,
  type TranscriptItem,
} from "@/features/chats/client";
import {
  firstLinks,
  orderedLinks,
  folderLabel,
  goneWords,
  lineCount,
  turnClock,
} from "@/features/chats/model";
import { cutName } from "@/features/chats/files";
import {
  fileCounts,
  fileKind,
  fileLabel,
  runningPlan,
  tokens,
} from "@/features/chats/reports";
import { syncSubAgentLinkWorkspaceGeneration } from "@/features/chats/sub-agent-link-writes";
import {
  SubAgentTree,
  type AgentTreeState,
} from "@/features/chats/SubAgentTree";
import { useChatFeature } from "@/features/chats/use-chats";
import { useSubAgentTicketLinks } from "@/features/chats/use-sub-agent-ticket-links";
import { formatDateTime } from "@/lib/format";
import type { AgentBranch } from "@/features/chats/sub-agents";
import type { Document } from "@/features/documents/api";
import {
  DocumentNavigation,
  PlanNavigation,
  ProjectNavigation,
} from "@/features/documents/navigation";
import {
  useActiveMainObjectDocumentId,
  useMainObjectDocumentOpener,
} from "@/features/tabs/document-tab-opener";
import { PlanSplitBar } from "@/features/plans/PlanProgress";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import {
  AllTicketsNavigation,
  BesideTicket,
  TicketNavigation,
} from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import {
  isPromoteClick,
  readDetailsSectionOpen,
  writeDetailsSectionOpen,
} from "@/features/tabs/record-tab-navigation";
import { mainObjectKey } from "@/features/tabs/tabs-storage";
import {
  ActiveChatTabContext,
  fileTabTitle,
  focusChatFilePreview,
  modeOfTab,
  turnChangesScope,
  turnChangesTarget,
  type InspectMode,
  type OpenChatFile,
} from "./chat-file-tabs";
import {
  tabKey,
  type OwnerTabs,
  type TabTarget,
} from "@/features/tabs/owner-tabs";
import {
  conversationFiles,
  filterLinkedFiles,
  linkedMessageFiles,
} from "./files";
import { stepScreenshots } from "./step-screenshots";

const EMPTY_CONVERSATION: ReturnType<typeof conversationFiles> = {
  files: [],
  attachments: [],
  images: [],
  links: [],
};
const EMPTY_SUB_AGENT_FILES: {
  file: ChangedFile;
  reportId: string;
  scope?: string;
}[] = [];
const EMPTY_LINKED_FILES: ReadonlyMap<string, TabTarget> = new Map();
const STREAMING_LINKS_CACHE_LIMIT = 32;
const streamingLinksCache = new Map<string, ReadonlyMap<string, TabTarget>>();

/**
 * Prefix of a streaming response up through the last line that can introduce or
 * complete a Markdown image, attachment link, or reference definition. Plain
 * prose appended on subsequent lines produces an identical string, avoiding
 * full Markdown re-parses on every streamed token.
 */
function streamingRelevantText(text: string): string {
  if (!text.includes("![") && !text.includes("ticketd://attachment/")) {
    return "";
  }
  const lastMarker = Math.max(
    text.lastIndexOf("!["),
    text.lastIndexOf("]("),
    text.lastIndexOf("ticketd://attachment/"),
    text.lastIndexOf("]:"),
  );
  if (lastMarker < 0) return "";
  let lineEnd = text.indexOf("\n", lastMarker);
  if (lineEnd < 0) return text;
  if (
    text.startsWith("]:", lastMarker) &&
    /^[ \t]*$/.test(text.slice(lastMarker + 2, lineEnd))
  ) {
    const nextLineEnd = text.indexOf("\n", lineEnd + 1);
    if (nextLineEnd < 0) return text;
    lineEnd = nextLineEnd;
  }
  return text.slice(0, lineEnd + 1);
}

function streamingResponseLinks(text: string): ReadonlyMap<string, TabTarget> {
  const relevant = streamingRelevantText(text);
  if (!relevant) return EMPTY_LINKED_FILES;
  const cached = streamingLinksCache.get(relevant);
  if (cached) return cached;
  const parsed = linkedMessageFiles(relevant);
  if (streamingLinksCache.size >= STREAMING_LINKS_CACHE_LIMIT) {
    const oldest = streamingLinksCache.keys().next().value;
    if (oldest !== undefined) streamingLinksCache.delete(oldest);
  }
  streamingLinksCache.set(relevant, parsed);
  return parsed;
}

function conversationFilesForSidebar(
  items: readonly TranscriptItem[],
  open: boolean,
  visible: boolean,
) {
  if (!open) return EMPTY_CONVERSATION;
  if (!visible) return conversationFiles(items, false);
  const last = items.at(-1);
  if (last?.kind === "response" && last.state === "streaming") {
    let hasEarlierStreaming = false;
    for (let i = 0; i < items.length - 1; i += 1) {
      const item = items[i];
      if (item?.kind === "response" && item.state === "streaming") {
        hasEarlierStreaming = true;
        break;
      }
    }
    if (!hasEarlierStreaming) {
      const base = conversationFiles(items.slice(0, -1), true);
      const extra = streamingResponseLinks(last.text);
      if (extra.size === 0) return base;
      const seen = new Set(base.links.map(([key]) => key));
      const merged = [...base.links];
      for (const entry of extra) {
        if (!seen.has(entry[0])) {
          seen.add(entry[0]);
          merged.push(entry);
        }
      }
      return merged.length === base.links.length
        ? base
        : { ...base, links: merged };
    }
  }
  return conversationFiles(items, true);
}

/** Design v4 names the folder by its last two path parts: "ticketd-wt/cache-fix". */
function folderTail(folder: ChatSnapshot["chat"]["folder"]): string {
  if (folder.managed) return folderLabel(folder);
  const parts = folder.path.split(/[/\\]/).filter(Boolean);
  return parts.length > 1 ? parts.slice(-2).join("/") : folderLabel(folder);
}

function selectedBranch(
  branches: readonly AgentBranch[],
  id: string,
): AgentBranch | undefined {
  for (const branch of branches) {
    if (branch.agent.id === id) return branch;
    const child = selectedBranch(branch.children, id);
    if (child) return child;
  }
}

function subAgentFileEntries(
  agent: AgentBranch["agent"],
  items: readonly TranscriptItem[],
): { file: ChangedFile; reportId: string; scope?: string }[] {
  const byPath = new Map<
    string,
    { file: ChangedFile; reportId: string; scope?: string }
  >();
  for (const file of agent.files ?? []) {
    byPath.set(file.open_path, { file, reportId: "" });
  }
  for (const item of items) {
    if (item.kind === "files" && item.owner === agent.id) {
      for (const file of item.files) {
        const existing = byPath.get(file.open_path);
        byPath.set(file.open_path, {
          file: existing?.file ?? file,
          reportId: item.id,
          scope: turnChangesScope(item.turn_id, item.owner, item.id),
        });
      }
    }
  }
  return [...byPath.values()];
}

function SubAgentAboutSection({
  ownerKey,
  agent,
  chatFolder,
}: {
  ownerKey: string;
  agent: AgentBranch["agent"];
  chatFolder: string;
}) {
  const [open, setOpenState] = useState(
    () => readDetailsSectionOpen(ownerKey, "About this sub-agent") ?? true,
  );
  const bodyId = useId();
  const folder = agent.folder?.trim();
  const differingFolder =
    folder && folder !== "." && folder !== chatFolder ? folder : undefined;
  const started = turnClock(agent.started_at);
  const rows: { label: string; value: string; tooltip?: string }[] = [];
  if (agent.type?.trim())
    rows.push({ label: "Type", value: agent.type.trim() });
  if (agent.capabilities.model && agent.model?.trim()) {
    rows.push({ label: "Model", value: agent.model.trim() });
  }
  if (started) {
    rows.push({
      label: "Started",
      value: started,
      tooltip: formatDateTime(agent.started_at),
    });
  }
  if (agent.steps_count !== undefined && agent.steps_count > 0) {
    rows.push({ label: "Steps", value: String(agent.steps_count) });
  }
  if (agent.usage?.total_tokens !== undefined) {
    rows.push({ label: "Tokens", value: tokens(agent.usage.total_tokens) });
  }
  if (differingFolder) {
    rows.push({
      label: "Folder",
      value: differingFolder,
      tooltip: differingFolder,
    });
  }
  if (rows.length === 0) return null;
  const toggle = () => {
    setOpenState((current) => {
      const next = !current;
      writeDetailsSectionOpen(ownerKey, "About this sub-agent", next);
      return next;
    });
  };
  return (
    <section className="rail-section" aria-label="About this sub-agent">
      <button
        type="button"
        className="rail-section-toggle"
        aria-label="About this sub-agent"
        aria-expanded={open}
        aria-controls={bodyId}
        onClick={toggle}
      >
        <span>About this sub-agent</span>
        <ChevronDown
          size={14}
          className="rail-section-chevron"
          aria-hidden="true"
        />
      </button>
      {open && (
        <dl id={bodyId} className="rail-kv">
          {rows.map((row) => (
            <div key={row.label} className="rail-kv-row">
              <dt className="rail-kv-key">{row.label}</dt>
              <dd className="rail-kv-value">
                {row.tooltip ? (
                  <Tooltip content={row.tooltip}>
                    <span>{row.value}</span>
                  </Tooltip>
                ) : (
                  row.value
                )}
              </dd>
            </div>
          ))}
        </dl>
      )}
    </section>
  );
}

function SubAgentTicketsSection({
  ownerKey,
  chatId,
  chatTitle,
  agentId,
  tickets,
  canRemove,
  beside,
  beforeOpenTicket,
  onClosePopover,
}: {
  ownerKey: string;
  chatId: string;
  chatTitle: string;
  agentId: string;
  tickets: readonly SubAgentLinkedTicket[];
  canRemove: boolean;
  beside: string | null;
  beforeOpenTicket: (reference: string) => void;
  onClosePopover?: (() => void) | undefined;
}) {
  const [open, setOpenState] = useState(
    () => readDetailsSectionOpen(ownerKey, "Tickets") ?? true,
  );
  const bodyId = useId();
  const {
    visibleTickets,
    undone,
    error,
    undoButton,
    undoBanner,
    chipNodes,
    chipButtons,
    unlink,
    undo,
  } = useSubAgentTicketLinks({ chatId, agentId, tickets });
  if (visibleTickets.length === 0 && !undone && !error) return null;
  const toggle = () => {
    setOpenState((current) => {
      const next = !current;
      writeDetailsSectionOpen(ownerKey, "Tickets", next);
      return next;
    });
  };
  const named = visibleTickets.length > 1;
  return (
    <section className="rail-section" aria-label="Tickets">
      <button
        type="button"
        className="rail-section-toggle"
        aria-label="Tickets"
        aria-expanded={open}
        aria-controls={bodyId}
        onClick={toggle}
      >
        <span>Tickets</span>
        <ChevronDown
          size={14}
          className="rail-section-chevron"
          aria-hidden="true"
        />
        {visibleTickets.length > 0 && (
          <span className="rail-section-meta">{visibleTickets.length}</span>
        )}
      </button>
      {open && (
        <div id={bodyId} className="rail-list">
          {visibleTickets.map((ticket) => {
            const gone = ticket.trashed ? goneWords("trashed") : "";
            const name = `${ticket.reference} ${ticket.title}${gone}`;
            const record: LinkedRecord = {
              kind: "ticket",
              id: ticket.id,
              reference: ticket.reference,
              title: ticket.title,
              status: ticket.status,
            };
            return (
              <div
                key={ticket.id}
                ref={(node) => {
                  if (node) chipNodes.current.set(ticket.id, node);
                  else chipNodes.current.delete(ticket.id);
                }}
                className="rail-record-wrap"
              >
                <RailRecordRow
                  record={record}
                  named={named}
                  beside={beside}
                  backLabel={`Back to ${chatTitle}`}
                  trashed={ticket.trashed}
                  beforeOpenTicket={beforeOpenTicket}
                  onClosePopover={onClosePopover}
                  onRemove={canRemove ? () => void unlink(ticket) : undefined}
                  buttonRef={(node) => {
                    if (node) chipButtons.current.set(ticket.id, node);
                    else chipButtons.current.delete(ticket.id);
                  }}
                />
                {canRemove && (
                  <button
                    type="button"
                    className="rail-row-remove"
                    aria-label={`Remove the link to ${name}`}
                    onClick={() => void unlink(ticket)}
                  >
                    <X size={13} aria-hidden />
                  </button>
                )}
              </div>
            );
          })}
          {undone && (
            <div
              ref={undoBanner}
              className="chat-subagent-undo rail-subagent-undo"
              role="status"
            >
              <span>
                {undone.confirmed ? (
                  <>
                    Removed the link to{" "}
                    <Reference>{undone.ticket.reference}</Reference> ·
                    Auto-relink suppressed
                  </>
                ) : (
                  <>
                    Removing the link to{" "}
                    <Reference>{undone.ticket.reference}</Reference>…
                  </>
                )}
              </span>
              <Button
                ref={undoButton}
                variant="ghost"
                size="xs"
                aria-label={`Undo removing link to ${undone.ticket.reference}`}
                onClick={() => void undo(undone.ticket)}
              >
                Undo
              </Button>
            </div>
          )}
          {error && (
            <p role="alert" className="rail-tree-failure">
              {error}
            </p>
          )}
        </div>
      )}
    </section>
  );
}

/** The files Details lists before "Show N more". */
const FILE_ROWS = 8;
/** One row past the limit shows rather than a line that says one more. */
const firstRows = <T,>(rows: T[], all: boolean) =>
  all || rows.length <= FILE_ROWS + 1 ? rows : rows.slice(0, FILE_ROWS);

const baseName = (path: string) => path.split(/[/\\]/).at(-1) || path;

const RailRecordRow = memo(function RailRecordRow({
  record,
  named,
  beside,
  backLabel,
  trashed = false,
  beforeOpenTicket,
  onClosePopover,
  onRemove,
  buttonRef,
}: {
  record: LinkedRecord;
  /** Says a ticket's title beside its ID: with more than one ticket. */
  named: boolean;
  beside: string | null;
  backLabel: string;
  trashed?: boolean | undefined;
  beforeOpenTicket: (reference: string) => void;
  onClosePopover?: (() => void) | undefined;
  onRemove?: ((record: LinkedRecord) => void) | undefined;
  buttonRef?: ((node: HTMLButtonElement | null) => void) | undefined;
}) {
  const openTicket = useContext(TicketNavigation);
  const openInAll = useContext(AllTicketsNavigation);
  const openDocument = useContext(DocumentNavigation);
  const openDocumentInTabs = useMainObjectDocumentOpener();
  const activeDocumentId = useActiveMainObjectDocumentId();
  const activeChatTabKey = useContext(ActiveChatTabContext);
  const openPlan = useContext(PlanNavigation);
  const openProject = useContext(ProjectNavigation);
  const menu = useChatMenuActions();
  const icon =
    record.kind === "ticket" ? (
      <StatusIcon
        status={record.status}
        own={record.project_status}
        size={14}
        decorative
      />
    ) : record.kind === "project" ? (
      <ProjectIcon project={record} />
    ) : record.kind === "plan" ? (
      <Layers size={14} aria-hidden />
    ) : (
      <FileText size={14} aria-hidden />
    );
  // A ticket is named by its ID, the rest by title. Only a
  // Document's source ticket stays as a note (or a trashed ticket marker).
  const gone = trashed ? goneWords("trashed") : "";
  const rightMeta = trashed
    ? gone.trim()
    : record.kind === "document"
      ? record.origin_ticket?.trim()
      : undefined;
  const rowLabel =
    record.kind !== "ticket" ? (
      record.title
    ) : named ? (
      <>
        {record.reference}
        <span className="rail-row-name">{record.title}</span>
      </>
    ) : (
      record.reference
    );
  const name =
    record.kind === "ticket"
      ? `${record.reference} ${record.title}${gone}`
      : record.kind === "project"
        ? `the Project ${record.title}`
        : record.kind === "plan"
          ? `the Plan ${record.title}`
          : `the Document ${record.title}`;
  if (
    record.kind === "project" &&
    (!openProject || isArchivedProjectRecord(record))
  ) {
    return (
      <div className="rail-row" data-static="">
        <span className="rail-row-icon" aria-hidden="true">
          {icon}
        </span>
        <span className="rail-row-label truncate">{rowLabel}</span>
        {rightMeta && <span className="rail-row-meta">{rightMeta}</span>}
      </div>
    );
  }
  const open = (event?: { metaKey?: boolean; ctrlKey?: boolean }) => {
    const promote = isPromoteClick(event);
    switch (record.kind) {
      case "ticket":
        if (openTicket) beforeOpenTicket(record.reference);
        if (promote) {
          openTicket?.(record.reference, { promote: true });
        } else {
          openTicket?.(record.reference);
        }
        return;
      case "project":
        onClosePopover?.();
        openProject?.(record.id);
        return;
      case "plan":
        onClosePopover?.();
        if (promote) {
          openPlan?.(record.id, { promote: true, title: record.title });
        } else {
          openPlan?.(record.id);
        }
        return;
      case "document":
        // Always open the Document itself — even when the row also displays its source ticket ID.
        onClosePopover?.();
        if (openDocumentInTabs) {
          openDocumentInTabs(record.id, { title: record.title });
        } else {
          openDocument?.(record.id, backLabel);
        }
        return;
    }
  };
  const canOpen =
    record.kind === "ticket"
      ? !!openTicket
      : record.kind === "project"
        ? !!openProject
        : record.kind === "plan"
          ? !!openPlan
          : !!(openDocumentInTabs || openDocument);
  const isSelectedDocument =
    record.kind === "document" &&
    (activeDocumentId === record.id ||
      activeChatTabKey ===
        tabKey({ kind: "document", id: record.id, title: record.title }));
  const isSelectedTicket =
    record.kind === "ticket" &&
    (record.reference === beside ||
      activeChatTabKey ===
        tabKey({
          kind: "record",
          recordKind: "ticket",
          id: record.reference,
          reference: record.reference,
          title: record.reference,
        }));
  const isSelectedPlan =
    record.kind === "plan" &&
    activeChatTabKey ===
      tabKey({
        kind: "record",
        recordKind: "plan",
        id: record.id,
        title: record.title,
      });
  const isSelected = isSelectedTicket || isSelectedPlan || isSelectedDocument;
  return (
    <ContextMenuTarget
      label={`${record.kind === "ticket" ? record.reference : record.title} actions`}
      ring="row"
      selected={isSelected}
      menu={() => (
        <LinkChipRows
          openLabel={
            record.kind === "ticket" && openInAll ? "Open beside Chat" : "Open"
          }
          reference={record.kind === "ticket" ? record.reference : undefined}
          markdown={linkedRecordMarkdown(record)}
          actions={menu}
          onOpen={canOpen ? open : undefined}
          onOpenInAll={
            record.kind === "ticket" && openInAll
              ? () => openInAll(record.reference)
              : undefined
          }
          onRemove={onRemove && (() => onRemove(record))}
        />
      )}
    >
      <button
        ref={buttonRef}
        type="button"
        className="rail-row"
        aria-label={`Open ${name}`}
        data-trashed={trashed ? "" : undefined}
        data-chat-ticket-link={
          record.kind === "ticket" ? record.reference : undefined
        }
        data-chat-document-link={
          record.kind === "document" ? record.id : undefined
        }
        aria-current={isSelected ? "true" : undefined}
        onClick={(event) => open(event)}
      >
        <span className="rail-row-icon" aria-hidden="true">
          {icon}
        </span>
        <span className="rail-row-label truncate">{rowLabel}</span>
        {rightMeta && (
          <span className="rail-row-meta" data-mono={trashed ? undefined : ""}>
            {rightMeta}
          </span>
        )}
      </button>
    </ContextMenuTarget>
  );
});

export const RightChatSidebar = memo(function RightChatSidebar({
  id,
  snapshot,
  visible = true,
  branches,
  selected,
  select,
  close,
  open,
  beside,
  inspecting,
  openedFromDetails,
  compact,
  maximized,
  drawerHost,
  returnFocus,
  tabStore,
  besideTicket,
  allowFloatingComposer,
  canReview,
  composerBridge,
  onPreview,
  onTicketFromDetails,
  onBackToDetails,
  onToggleMaximize,
  onCloseInspector,
  detailsMode,
  treeState,
  onTreeStateChange,
}: {
  id: string;
  snapshot: ChatSnapshot;
  visible?: boolean;
  branches: AgentBranch[];
  selected: string | null;
  select: (id: string | null) => void;
  close: () => void;
  open: boolean;
  beside: boolean;
  inspecting: boolean;
  openedFromDetails: boolean;
  compact: boolean;
  maximized: boolean;
  drawerHost: HTMLDivElement | null;
  returnFocus: RefObject<HTMLButtonElement | null>;
  tabStore: OwnerTabs;
  besideTicket?: BesideTicketProps | undefined;
  allowFloatingComposer?: boolean | undefined;
  canReview?: boolean | undefined;
  composerBridge?: InspectorComposerBridgeStore | undefined;
  onPreview: OpenChatFile;
  onTicketFromDetails?: (() => void) | undefined;
  onBackToDetails: () => void;
  onToggleMaximize: () => void;
  onCloseInspector: () => void;
  detailsMode?: "column" | "popover" | undefined;
  treeState?: AgentTreeState | undefined;
  onTreeStateChange?: Dispatch<SetStateAction<AgentTreeState>> | undefined;
}) {
  const { chat, items } = snapshot;
  const { status: gitStatus } = useChatGitStatus(open ? chat : null);
  const {
    open: openTabs,
    active: activeTabKey,
    panelOpen: tabsPanelOpen,
    selectionVersion,
  } = useSyncExternalStore(tabStore.subscribe, tabStore.snapshot);
  const highlightedTabKey = tabsPanelOpen ? activeTabKey : null;
  const popoverRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open || detailsMode !== "popover") return;
    const root = popoverRef.current;
    if (root) {
      const firstSection = root.querySelector<HTMLElement>(
        ".rail-section-toggle",
      );
      const fallback = root.querySelector<HTMLElement>(
        'button:not(:disabled), [tabindex="0"]',
      );
      (firstSection ?? fallback)?.focus({ preventScroll: true });
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        document.querySelector(
          '[role="menu"], [data-slot="context-menu-content"], [data-slot="dropdown-menu-content"], [role="alertdialog"]',
        )
      ) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      close();
      returnFocus.current?.focus({ preventScroll: true });
    };
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (popoverRef.current?.contains(target)) return;
      if (returnFocus.current?.contains(target)) return;
      if (
        target instanceof Element &&
        target.closest(
          '[role="menu"], [data-radix-popper-content-wrapper], [data-slot="context-menu-content"], [data-slot="dropdown-menu-content"], [role="alertdialog"]',
        )
      ) {
        return;
      }
      const clickedInteractive =
        target instanceof Element &&
        Boolean(
          target.closest(
            'button, a[href], input, textarea, select, [role="button"], [role="tab"], [role="menuitem"], [role="radio"], [role="checkbox"], [contenteditable]:not([contenteditable="false"]), [tabindex]:not([tabindex="-1"])',
          ),
        );
      close();
      if (!clickedInteractive) {
        returnFocus.current?.focus({ preventScroll: true });
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open, detailsMode, close, returnFocus]);
  const activeTab = useMemo(
    () =>
      activeTabKey
        ? (openTabs.find((tab) => tab.key === activeTabKey) ?? null)
        : null,
    [activeTabKey, openTabs],
  );
  const tabMode = modeOfTab(activeTab ?? undefined);
  const ticketRef = besideTicket?.reference ?? null;
  const [trackedTabKey, setTrackedTabKey] = useState<string | null>(
    activeTab?.key ?? null,
  );
  const [trackedSelectionVersion, setTrackedSelectionVersion] =
    useState<number>(selectionVersion);
  const [trackedTicketRef, setTrackedTicketRef] = useState<string | null>(
    ticketRef,
  );
  const [selectedMode, setSelectedMode] = useState<InspectMode | null>(() =>
    ticketRef && !tabMode ? "ticket" : tabMode,
  );
  if (
    trackedTabKey !== (activeTab?.key ?? null) ||
    trackedSelectionVersion !== selectionVersion
  ) {
    setTrackedTabKey(activeTab?.key ?? null);
    setTrackedSelectionVersion(selectionVersion);
    if (tabMode) setSelectedMode(tabMode);
    else if (ticketRef) setSelectedMode("ticket");
  }
  if (trackedTicketRef !== ticketRef) {
    setTrackedTicketRef(ticketRef);
    if (ticketRef) setSelectedMode("ticket");
    else if (tabMode) setSelectedMode(tabMode);
  }
  const scrollPositionsRef = useRef(new Map<string, number>());
  const railScrollRef = useRef<HTMLDivElement | null>(null);
  const attachRailScroll = useCallback((element: HTMLDivElement | null) => {
    railScrollRef.current = element;
    if (!element) return;
    const saved = scrollPositionsRef.current.get("rail");
    if (saved !== undefined) element.scrollTop = saved;
  }, []);
  useLayoutEffect(() => {
    if (inspecting || !open) return;
    const saved = scrollPositionsRef.current.get("rail");
    if (railScrollRef.current && saved !== undefined) {
      railScrollRef.current.scrollTop = saved;
    }
  }, [inspecting, open]);
  const [localTree, setLocalTree] = useState<AgentTreeState>(() => ({
    filter: "all",
    showEarlier: false,
    earlierTasks: new Set(),
  }));
  const tree = treeState ?? localTree;
  const setTree = onTreeStateChange ?? setLocalTree;
  const conversation = useMemo(
    () => conversationFilesForSidebar(items, open, visible),
    [items, open, visible],
  );
  const { files, attachments, images, links } = conversation;
  const subAgent =
    open && selected ? selectedBranch(branches, selected) : undefined;
  const screenshotOwner = subAgent?.agent.id;
  const screenshots = useMemo(
    () =>
      open
        ? stepScreenshots(items).filter(
            ({ owner }) => !screenshotOwner || owner === screenshotOwner,
          )
        : [],
    [items, open, screenshotOwner],
  );
  const lastScreenshot = screenshots.at(-1);
  const screenshotTarget: TabTarget | undefined = lastScreenshot && {
    kind: "pictures",
    pictureId: lastScreenshot.picture.id,
    title: "Screenshots",
  };
  const subAgentFiles = useMemo(
    () =>
      open && subAgent
        ? subAgentFileEntries(subAgent.agent, items)
        : EMPTY_SUB_AGENT_FILES,
    [items, open, subAgent],
  );
  const shownFiles = subAgent ? subAgentFiles : files;
  const shownAttachments = subAgent ? [] : attachments;
  const shownImages = subAgent ? [] : images;
  const [workspace, setWorkspace] = useState<string>();
  const needsWorkspace = !!(images.length && links.length);
  useEffect(() => {
    if (!needsWorkspace) return;
    let shown = true;
    void cardWorkspace().then(
      (workspaceId) => {
        if (shown) setWorkspace(workspaceId);
      },
      () => {},
    );
    return () => {
      shown = false;
    };
  }, [needsWorkspace]);
  const linkedFiles = useMemo(
    () => filterLinkedFiles(links, images, workspace),
    [images, links, workspace],
  );
  const shownLinkedFiles = subAgent ? [] : linkedFiles;
  const [allFiles, setAllFiles] = useState(false);
  const [allLinks, setAllLinks] = useState(false);
  const names = shownFiles.map(({ file }) => baseName(file.path));
  const sharedNames = new Set(
    names.filter((name, index) => names.indexOf(name) !== index),
  );
  const fileCount =
    shownFiles.length +
    shownAttachments.length +
    shownImages.length +
    shownLinkedFiles.length;
  const previewFromDrawer = useRef(false);
  const openPreview = (file: TabTarget, opener?: HTMLElement) => {
    previewFromDrawer.current = drawerHost !== null;
    onPreview(file, opener);
  };
  const plan = useMemo(
    () => (open ? runningPlan(items) : undefined),
    [items, open],
  );
  const hasPlan = !!plan?.steps.length;
  const currentStep =
    plan?.steps.find((step) => step.status === "in_progress") ??
    plan?.steps.find((step) => step.status !== "completed");
  // The Plan section above covers a Plan the Chat is running.
  const contextRecords =
    plan && hasPlan
      ? chat.links.filter((record) => record.kind !== "plan")
      : chat.links;
  const shownRecords = firstLinks(orderedLinks(contextRecords), allLinks);
  const namedTickets =
    contextRecords.filter((record) => record.kind === "ticket").length > 1;
  const hasContext = !!(
    chat.folder.path ||
    chat.links.length ||
    chat.context ||
    chat.workflow_guide
  );
  const chatOwnerKey = mainObjectKey("chat", chat.id);
  const [filesOpen, setFilesOpenState] = useState(
    () => readDetailsSectionOpen(chatOwnerKey, "Files") ?? true,
  );
  const [planOpen, setPlanOpenState] = useState<boolean | null>(
    () => readDetailsSectionOpen(chatOwnerKey, "Plan") ?? null,
  );
  // Design v4 shows every section open, the Plan's step in hand included.
  const isPlanOpen = planOpen ?? true;
  const [contextOpen, setContextOpenState] = useState(
    () => readDetailsSectionOpen(chatOwnerKey, "Context") ?? true,
  );
  const setFilesOpen = (updater: (current: boolean) => boolean) => {
    setFilesOpenState((current) => {
      const next = updater(current);
      writeDetailsSectionOpen(chatOwnerKey, "Files", next);
      return next;
    });
  };
  const setPlanOpen = (next: boolean) => {
    writeDetailsSectionOpen(chatOwnerKey, "Plan", next);
    setPlanOpenState(next);
  };
  const setContextOpen = (updater: (current: boolean) => boolean) => {
    setContextOpenState((current) => {
      const next = updater(current);
      writeDetailsSectionOpen(chatOwnerKey, "Context", next);
      return next;
    });
  };
  const filesListId = useId();
  const planStepsId = useId();
  const contextBodyId = useId();
  const besideRef = useContext(BesideTicket);
  const navigateSettings = useContext(SettingsNavigation);
  const client = useChatClient();
  const { workspaceGeneration = 0 } = useChatFeature();
  useLayoutEffect(() => {
    syncSubAgentLinkWorkspaceGeneration(client, workspaceGeneration);
  }, [client, workspaceGeneration]);
  const statusLine = useStatusLine();
  const menu = useChatMenuActions(chat.id);
  const { copied, copy } = useCopy();
  const removeLink = (record: LinkedRecord) => {
    const link = { kind: record.kind, id: record.id };
    void client.removeLink(chat.id, link).then(
      () =>
        statusLine.show({
          message: `Removed the link to ${record.kind === "ticket" ? record.reference : record.title}`,
          undo: () => client.addLink(chat.id, link),
        }),
      (reason: unknown) => {
        const failure = describeFailure(
          reason,
          `remove the link to ${record.kind === "ticket" ? record.reference : record.title}`,
        );
        statusLine.show({
          tone: "error",
          message: `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          ...(failure.action === "retry" && {
            action: { label: "Retry", run: () => removeLink(record) },
          }),
        });
      },
    );
  };
  const guideButton = useRef<HTMLButtonElement>(null);
  const [guideEditor, setGuideEditor] = useState<Document | null>(null);
  const guide = useOpenChatGuide(setGuideEditor);
  const sheetContentRef = useRef<HTMLDivElement>(null);
  const contextLinks = useRef<HTMLDivElement>(null);
  const drawerTitle = useRef<HTMLHeadingElement>(null);
  const ticketOpener = useRef<{ reference: string; beside: boolean } | null>(
    null,
  );
  const restoreTicketLink = useCallback(() => {
    const opener = ticketOpener.current;
    ticketOpener.current = null;
    if (!opener?.beside) return false;
    const chip = [
      ...(contextLinks.current?.querySelectorAll<HTMLButtonElement>(
        "[data-chat-ticket-link]",
      ) ?? []),
    ].find((element) => element.dataset.chatTicketLink === opener.reference);
    if (!chip || chip.closest('[hidden], [inert], [aria-hidden="true"]'))
      return false;
    chip.focus({ preventScroll: true });
    return true;
  }, []);
  const focusComposerOnClose = useRef(false);
  useLayoutEffect(() => {
    const opener = ticketOpener.current;
    if (!opener) return;
    if (beside) {
      opener.beside = true;
      return;
    }
    if (!open) {
      ticketOpener.current = null;
      return;
    }
    if (!opener.beside || inspecting) return;
    if (drawerHost) {
      // Drawer stays open when stepping back from Ticket to Chat details.
      const frame = window.requestAnimationFrame(() => {
        if (!ticketOpener.current?.beside) return;
        if (!restoreTicketLink())
          drawerTitle.current?.focus({ preventScroll: true });
      });
      return () => window.cancelAnimationFrame(frame);
    }
    // Inbox beside-ticket restores workspace focus synchronously on commit;
    // yield one frame so the restored rail chip wins cleanly.
    const frame = window.requestAnimationFrame(() => {
      if (!ticketOpener.current?.beside || restoreTicketLink()) return;
      returnFocus.current
        ?.closest(".chat-layout")
        ?.querySelector<HTMLElement>("[data-chat-sidebar-heading]")
        ?.focus({ preventScroll: true });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [beside, drawerHost, inspecting, open, restoreTicketLink, returnFocus]);
  // The same functions on every update, so a record's row is drawn again only when it changed.
  const remove = useSteady(removeLink);
  const closePopover = useSteady(close);
  const beforeOpenTicket = useSteady((reference: string) => {
    ticketOpener.current = { reference, beside: false };
    onTicketFromDetails?.();
  });
  const planCounts = useMemo(() => {
    if (!plan) return null;
    const completed = plan.steps.filter(
      (step) => step.status === "completed",
    ).length;
    const inProgress = plan.steps.filter(
      (step) => step.status === "in_progress",
    ).length;
    const pending = plan.steps.length - completed - inProgress;
    return {
      completed,
      total: plan.steps.length,
      bar: {
        todo: pending,
        in_progress: inProgress,
        in_review: 0,
        done: completed,
        canceled: 0,
        duplicate: 0,
      },
    };
  }, [plan]);
  const detailsContent = (
    <ActiveChatTabContext value={highlightedTabKey}>
      <div
        className="rail-details-view"
        hidden={detailsMode ? false : inspecting}
      >
        {detailsMode === "popover" ? (
          // The popover opens on its first group; the heading names it for
          // assistive technology and focus only.
          <h2
            id="chat-sidebar-heading"
            data-chat-sidebar-heading=""
            className="sr-only"
            tabIndex={-1}
          >
            Details
          </h2>
        ) : (
          <div className="detail-header">
            {drawerHost && !inspecting && !detailsMode ? (
              <SheetTitle
                data-chat-sidebar-heading=""
                ref={drawerTitle}
                tabIndex={-1}
              >
                Details
              </SheetTitle>
            ) : (
              <h2
                id="chat-sidebar-heading"
                data-chat-sidebar-heading=""
                className="font-normal"
                tabIndex={-1}
              >
                Details
              </h2>
            )}
            <IconButton
              size="icon-compact"
              label="Close Details"
              onClick={close}
            >
              <X aria-hidden="true" />
            </IconButton>
          </div>
        )}
        <div
          ref={attachRailScroll}
          className="rail-scroll"
          data-chat-rail=""
          onScroll={(event) => {
            scrollPositionsRef.current.set(
              "rail",
              event.currentTarget.scrollTop,
            );
          }}
        >
          <SubAgentTree
            chat={chat}
            items={items}
            branches={branches}
            selected={selected}
            select={select}
            openFile={openPreview}
            state={tree}
            setState={setTree}
          />
          {subAgent && (
            <SubAgentAboutSection
              key={`${chatOwnerKey}:${subAgent.agent.id}:about`}
              ownerKey={chatOwnerKey}
              agent={subAgent.agent}
              chatFolder={chat.folder.path}
            />
          )}
          {(fileCount > 0 || screenshotTarget) && (
            <section className="rail-section" aria-label="Files">
              <button
                type="button"
                className="rail-section-toggle"
                aria-label="Files"
                aria-expanded={filesOpen}
                aria-controls={filesListId}
                onClick={() => setFilesOpen((current) => !current)}
              >
                <span>Files</span>
                <ChevronDown
                  size={14}
                  className="rail-section-chevron"
                  aria-hidden="true"
                />
                {fileCount > 0 && (
                  <span className="rail-section-meta">{fileCount}</span>
                )}
              </button>
              {filesOpen && (
                <ul id={filesListId} className="rail-list">
                  {screenshotTarget && (
                    <li>
                      <button
                        type="button"
                        className="rail-row"
                        aria-label={`Screenshots, ${screenshots.length}`}
                        aria-current={
                          highlightedTabKey === tabKey(screenshotTarget)
                            ? "true"
                            : undefined
                        }
                        onClick={(event) =>
                          openPreview(screenshotTarget, event.currentTarget)
                        }
                      >
                        <span className="rail-row-icon" aria-hidden="true">
                          <Image aria-hidden />
                        </span>
                        <span className="rail-row-label">Screenshots</span>
                        <span className="rail-row-meta">
                          {screenshots.length}
                        </span>
                      </button>
                    </li>
                  )}
                  {firstRows(
                    [
                      ...shownFiles.map(({ file, reportId, scope }) => {
                        const name = baseName(file.path);
                        const location =
                          sharedNames.has(name) ||
                          /^(?:[a-z]:|~)?[/\\]/i.test(file.path)
                            ? file.path.split(/[/\\]/).at(-2)
                            : undefined;
                        const diffTarget: TabTarget =
                          reportId && scope
                            ? turnChangesTarget(reportId, scope, file.open_path)
                            : {
                                kind: "diff",
                                path: file.open_path,
                                title: fileTabTitle(file.path),
                              };
                        const isActiveRow =
                          highlightedTabKey === tabKey(diffTarget);
                        const counts =
                          file.added_lines != null && file.removed_lines != null
                            ? fileCounts(file)
                            : fileKind(file);
                        return (
                          <ContextMenuTarget
                            key={file.open_path}
                            label={`${file.path} actions`}
                            ring="row"
                            menu={() => (
                              <ChangedFileRows
                                relativePath={file.path}
                                openPath={file.open_path}
                                actions={menu}
                                onOpenInTab={() => openPreview(diffTarget)}
                              />
                            )}
                          >
                            <li>
                              <Tooltip content={file.path}>
                                <button
                                  type="button"
                                  className="rail-row"
                                  aria-label={fileLabel(file, true)}
                                  aria-current={
                                    isActiveRow ? "true" : undefined
                                  }
                                  onClick={(event) => {
                                    openPreview(
                                      diffTarget,
                                      event.currentTarget,
                                    );
                                  }}
                                >
                                  <span
                                    className="rail-row-icon"
                                    aria-hidden="true"
                                  >
                                    <FileDiff aria-hidden />
                                  </span>
                                  <span className="rail-row-label truncate">
                                    {cutName(name)}
                                    {location && (
                                      <span className="rail-row-folder">
                                        {location}
                                      </span>
                                    )}
                                  </span>
                                  {!file.confirmed ? (
                                    <span className="rail-row-meta">
                                      Not confirmed
                                    </span>
                                  ) : (
                                    counts && (
                                      <span
                                        className="rail-row-meta"
                                        data-mono=""
                                      >
                                        {file.added_lines != null &&
                                        file.removed_lines != null ? (
                                          <>
                                            <span className="rail-diff-add">{`+${lineCount(file.added_lines)}`}</span>
                                            {file.removed_lines > 0 && (
                                              <>
                                                {" "}
                                                <span className="rail-diff-del">{`\u2212${lineCount(file.removed_lines)}`}</span>
                                              </>
                                            )}
                                          </>
                                        ) : (
                                          counts
                                        )}
                                      </span>
                                    )
                                  )}
                                </button>
                              </Tooltip>
                            </li>
                          </ContextMenuTarget>
                        );
                      }),
                      ...shownAttachments.map((file) => {
                        const sentTarget: TabTarget = {
                          kind: "sent",
                          title: file.name,
                          file,
                        };
                        const isActiveRow =
                          highlightedTabKey === tabKey(sentTarget);
                        return (
                          <li key={file.id}>
                            <button
                              type="button"
                              className="rail-row"
                              aria-current={isActiveRow ? "true" : undefined}
                              onClick={(event) =>
                                openPreview(sentTarget, event.currentTarget)
                              }
                            >
                              <span
                                className="rail-row-icon"
                                aria-hidden="true"
                              >
                                <File aria-hidden />
                              </span>
                              <span className="rail-row-label truncate">
                                {file.name}
                              </span>
                            </button>
                          </li>
                        );
                      }),
                      ...shownImages.map((file) => {
                        const attTarget: TabTarget = {
                          kind: "attachment",
                          title: file.display_name,
                          target: { id: file.id, initial: file },
                        };
                        const isActiveRow =
                          highlightedTabKey === tabKey(attTarget);
                        return (
                          <li key={file.id}>
                            <button
                              type="button"
                              className="rail-row"
                              aria-current={isActiveRow ? "true" : undefined}
                              onClick={(event) =>
                                openPreview(attTarget, event.currentTarget)
                              }
                            >
                              <span
                                className="rail-row-icon"
                                aria-hidden="true"
                              >
                                <Image aria-hidden />
                              </span>
                              <span className="rail-row-label truncate">
                                {file.display_name}
                              </span>
                            </button>
                          </li>
                        );
                      }),
                      ...shownLinkedFiles.map(([key, file]) => {
                        const isActiveRow = highlightedTabKey === tabKey(file);
                        return (
                          <li key={key}>
                            <button
                              type="button"
                              className="rail-row"
                              aria-current={isActiveRow ? "true" : undefined}
                              onClick={(event) =>
                                openPreview(file, event.currentTarget)
                              }
                            >
                              <span
                                className="rail-row-icon"
                                aria-hidden="true"
                              >
                                {file.kind === "image" ? (
                                  <Image aria-hidden />
                                ) : (
                                  <File aria-hidden />
                                )}
                              </span>
                              <span className="rail-row-label truncate">
                                {file.title}
                              </span>
                            </button>
                          </li>
                        );
                      }),
                    ],
                    allFiles,
                  )}
                  {fileCount > FILE_ROWS + 1 && (
                    <li>
                      <button
                        type="button"
                        className="rail-row-more"
                        aria-expanded={allFiles}
                        onClick={() => setAllFiles(!allFiles)}
                      >
                        {allFiles
                          ? "Show fewer"
                          : `Show ${fileCount - FILE_ROWS} more`}
                      </button>
                    </li>
                  )}
                </ul>
              )}
            </section>
          )}
          {subAgent && (
            <SubAgentTicketsSection
              key={`${workspaceGeneration}:${chat.id}:${subAgent.agent.id}:tickets`}
              ownerKey={chatOwnerKey}
              chatId={chat.id}
              chatTitle={chat.title}
              agentId={subAgent.agent.native_id ?? subAgent.agent.id}
              tickets={subAgent.agent.linked_tickets ?? []}
              canRemove={chat.retention !== "trashed"}
              beside={besideRef}
              beforeOpenTicket={(reference) => {
                ticketOpener.current = { reference, beside: false };
                onTicketFromDetails?.();
              }}
              onClosePopover={detailsMode === "popover" ? close : undefined}
            />
          )}
          {!subAgent && <ChatSavedArtifacts chatId={chat.id} />}
          {!subAgent && plan && hasPlan && planCounts && (
            <section className="rail-section" aria-label="Plan">
              <button
                type="button"
                className="rail-section-toggle"
                aria-label="Plan"
                aria-expanded={isPlanOpen}
                aria-controls={planStepsId}
                onClick={() => setPlanOpen(!isPlanOpen)}
              >
                <span>Plan</span>
                <ChevronDown
                  size={14}
                  className="rail-section-chevron"
                  aria-hidden="true"
                />
                <span className="rail-section-meta">
                  {planCounts.completed} of {planCounts.total}
                </span>
              </button>
              <PlanSplitBar
                name="Plan progress"
                counts={planCounts.bar}
                decorative
                className="rail-plan-bar"
              />
              {isPlanOpen && (
                <div id={planStepsId} className="rail-list">
                  {/* Design v4: the bar, then only the step in hand. */}
                  {currentStep && (
                    <div className="rail-row" data-static="">
                      <span className="rail-row-icon" aria-hidden="true">
                        {currentStep.status === "in_progress" ? (
                          <Spinner aria-hidden />
                        ) : (
                          <Circle aria-hidden />
                        )}
                      </span>
                      <span className="rail-row-label truncate">
                        {currentStep.text}
                      </span>
                    </div>
                  )}
                </div>
              )}
            </section>
          )}
          {!subAgent && hasContext && (
            <section className="rail-section" aria-label="Context">
              <button
                type="button"
                className="rail-section-toggle"
                aria-label="Context"
                aria-expanded={contextOpen}
                aria-controls={contextBodyId}
                onClick={() => setContextOpen((current) => !current)}
              >
                <span>Context</span>
                <ChevronDown
                  size={14}
                  className="rail-section-chevron"
                  aria-hidden="true"
                />
                {chat.context && (
                  <span className="rail-section-meta">
                    {tokens(chat.context.used)} / {tokens(chat.context.window)}
                  </span>
                )}
              </button>
              {contextOpen && (
                <div id={contextBodyId} className="rail-list">
                  {(chat.folder.path || chat.folder.name) && (
                    <ContextMenuTarget
                      label={`${folderLabel(chat.folder)} folder actions`}
                      ring="row"
                      menu={() => (
                        <FolderRows
                          path={chat.folder.path}
                          branch={
                            chat.folder.branch?.name ??
                            (gitStatus?.is_git_repo
                              ? gitStatus.branch
                              : undefined) ??
                            undefined
                          }
                          missing={chat.folder.missing}
                          actions={menu}
                          onManage={
                            navigateSettings
                              ? () => navigateSettings("files")
                              : undefined
                          }
                        />
                      )}
                    >
                      <div className="w-full">
                        <Tooltip content={chat.folder.path}>
                          <button
                            type="button"
                            className="rail-row"
                            aria-label={`${folderLabel(chat.folder)}, ${chat.folder.managed ? "Managed" : chat.folder.missing ? "Missing" : "Local"}, copy path`}
                            onClick={() => void copy("Path", chat.folder.path)}
                          >
                            <span className="rail-row-icon" aria-hidden="true">
                              {chat.folder.missing ? (
                                <FolderX aria-hidden />
                              ) : (
                                <Folder aria-hidden />
                              )}
                            </span>
                            <span className="rail-row-label truncate">
                              {folderTail(chat.folder)}
                            </span>
                            {/* Design v4: a plain local folder has no note. */}
                            {(copied ||
                              chat.folder.managed ||
                              chat.folder.missing) && (
                              <span className="rail-row-meta">
                                {copied
                                  ? "Copied"
                                  : chat.folder.managed
                                    ? "Managed"
                                    : "Missing"}
                              </span>
                            )}
                          </button>
                        </Tooltip>
                      </div>
                    </ContextMenuTarget>
                  )}
                  {(chat.folder.branch?.name ||
                    (gitStatus?.is_git_repo && gitStatus.branch)) && (
                    <div className="rail-row" data-static="">
                      <span className="rail-row-icon" aria-hidden="true">
                        <GitBranch aria-hidden />
                      </span>
                      <span className="rail-row-label truncate">
                        <bdo dir="ltr">
                          {chat.folder.branch?.name ?? gitStatus?.branch}
                        </bdo>
                      </span>
                      {(chat.folder.branch?.kind === "detached" ||
                        (!chat.folder.branch && gitStatus?.detached)) && (
                        <span className="rail-row-meta">Detached</span>
                      )}
                      {gitStatus?.is_git_repo &&
                        (gitStatus.ahead > 0 || gitStatus.behind > 0) && (
                          <span className="rail-row-meta chat-git-branch-stats">
                            {gitStatus.ahead > 0 && (
                              <span className="chat-git-ahead">{`↑${gitStatus.ahead}`}</span>
                            )}
                            {gitStatus.behind > 0 && (
                              <span className="git-inspect-meta">{`↓${gitStatus.behind}`}</span>
                            )}
                          </span>
                        )}
                    </div>
                  )}
                  {!!contextRecords.length && (
                    <div
                      ref={contextLinks}
                      role="group"
                      aria-label="Linked records"
                      className="rail-list"
                    >
                      {shownRecords.map((record) => (
                        <RailRecordRow
                          key={`${record.kind}:${record.id}`}
                          record={record}
                          named={namedTickets}
                          beside={besideRef}
                          backLabel={`Back to ${chat.title}`}
                          beforeOpenTicket={beforeOpenTicket}
                          onClosePopover={
                            detailsMode === "popover" ? closePopover : undefined
                          }
                          onRemove={
                            chat.retention === "trashed" ? undefined : remove
                          }
                        />
                      ))}
                      {contextRecords.length > 7 && (
                        <button
                          type="button"
                          className="rail-row-more"
                          aria-expanded={allLinks}
                          onClick={() => setAllLinks(!allLinks)}
                        >
                          {allLinks
                            ? "Show fewer"
                            : `Show ${contextRecords.length - shownRecords.length} more`}
                        </button>
                      )}
                    </div>
                  )}
                  {chat.workflow_guide && (
                    <>
                      <button
                        ref={guideButton}
                        type="button"
                        className="rail-row"
                        aria-label={`Instructions, ${chat.workflow_guide.title || "AGENTS.md"}`}
                        disabled={
                          !chat.workflow_guide.available || guide.loading
                        }
                        onClick={() => {
                          if (chat.workflow_guide?.available) {
                            void guide.openGuide(
                              chat.workflow_guide.document_id,
                            );
                          }
                        }}
                      >
                        <span className="rail-row-icon" aria-hidden="true">
                          <FileText aria-hidden />
                        </span>
                        <span className="rail-row-label truncate">
                          Instructions
                        </span>
                        <span className="rail-row-meta" data-mono="">
                          {chat.workflow_guide.title || "AGENTS.md"}
                        </span>
                      </button>
                      {guide.failure && (
                        <p role="alert" className="rail-tree-failure">
                          {guide.failure}
                        </p>
                      )}
                    </>
                  )}
                </div>
              )}
            </section>
          )}
        </div>
        {guideEditor && (
          <ChatGuideEditor
            document={guideEditor}
            onClose={() => setGuideEditor(null)}
            resolveReturnFocus={() => guideButton.current}
          />
        )}
      </div>
    </ActiveChatTabContext>
  );
  // File and task tabs share a mounted reader, including unsaved line comments.
  const reviewingFile = inspecting && selectedMode !== "ticket";
  function closePanel() {
    if (inspecting) onCloseInspector();
    else close();
  }

  function focusMainComposer() {
    const target = (
      drawerHost ?? returnFocus.current?.closest(".chat-layout")
    )?.querySelector<HTMLTextAreaElement>(
      ".chat-pane form.chat-composer textarea",
    );
    if (target && !target.closest("[inert], [hidden]")) {
      target.focus({ preventScroll: true });
      target.setSelectionRange(target.value.length, target.value.length);
    }
  }

  const inspector = (
    <ChatArtifactInspector
      snapshot={snapshot}
      conversation={conversation}
      store={tabStore}
      workspace={workspace}
      besideTicket={besideTicket}
      compact={compact}
      maximized={maximized}
      drawerHost={reviewingFile ? drawerHost : null}
      openedFromDetails={openedFromDetails}
      allowFloatingComposer={allowFloatingComposer}
      {...(canReview !== undefined && { canReview })}
      composerBridge={composerBridge}
      selectedMode={selectedMode}
      onSelectMode={setSelectedMode}
      scrollPositionsRef={scrollPositionsRef}
      onBackToDetails={onBackToDetails}
      onToggleMaximize={onToggleMaximize}
      onClose={closePanel}
      onSendReviewClose={() => {
        if (!reviewingFile) focusComposerOnClose.current = true;
        onCloseInspector();
        if (reviewingFile) requestAnimationFrame(focusMainComposer);
      }}
    />
  );
  const content = (
    <>
      {(!inspecting || openedFromDetails) && detailsContent}
      {inspecting && (
        <>
          {drawerHost && !reviewingFile && (
            <SheetTitle className="sr-only">Artifact inspector</SheetTitle>
          )}
          {inspector}
        </>
      )}
    </>
  );
  if (detailsMode === "popover") {
    return open ? (
      <div
        id={id}
        ref={popoverRef}
        role="dialog"
        aria-label="Details"
        data-details-popover=""
        className="chat-details-popover"
      >
        {detailsContent}
      </div>
    ) : null;
  }
  if (detailsMode === "column") {
    return open ? (
      <aside
        id={id}
        data-chat-sidebar="rail"
        data-mode="details"
        aria-label="Chat details"
      >
        {detailsContent}
      </aside>
    ) : null;
  }
  return drawerHost && !reviewingFile ? (
    <Sheet
      open={open}
      onOpenChange={(next) => {
        if (!next) closePanel();
      }}
    >
      <SheetContent
        id={id}
        ref={sheetContentRef}
        container={drawerHost}
        data-chat-sidebar="drawer"
        data-mode={inspecting ? "inspector" : "details"}
        showCloseButton={false}
        returnFocus={returnFocus}
        onEscapeKeyDown={(event) => {
          const target = event.target;
          if (
            event.defaultPrevented ||
            (target instanceof Element &&
              !target.closest(".floating-composer-pill") &&
              Boolean(
                target.closest(
                  'input, textarea, select, [contenteditable]:not([contenteditable="false"]), [data-view-field], [data-find-input], .git-commit-drawer, .diff-comment-draft',
                ),
              ))
          ) {
            event.preventDefault();
            return;
          }
          if (inspecting) {
            const inspectorRoot =
              sheetContentRef.current?.querySelector<HTMLElement>(
                ".chat-inspector",
              );
            if (inspectorRoot) {
              const escapeEvent = new CustomEvent("ticketd:inspector-escape", {
                cancelable: true,
              });
              if (!inspectorRoot.dispatchEvent(escapeEvent)) {
                event.preventDefault();
                return;
              }
            }
          }
          if (inspecting && openedFromDetails) {
            event.preventDefault();
            onBackToDetails();
          }
        }}
        onOpenAutoFocus={(event) => {
          if (inspecting) {
            const preview = sheetContentRef.current?.querySelector<HTMLElement>(
              "[data-chat-file-preview]",
            );
            if (preview) {
              event.preventDefault();
              focusChatFilePreview(preview);
              return;
            }
          }
          if (!ticketOpener.current?.beside) return;
          event.preventDefault();
          if (!restoreTicketLink()) drawerTitle.current?.focus();
        }}
        onCloseAutoFocus={(event) => {
          if (focusComposerOnClose.current) {
            focusComposerOnClose.current = false;
            event.preventDefault();
            requestAnimationFrame(focusMainComposer);
            return;
          }
          if (!previewFromDrawer.current) return;
          previewFromDrawer.current = false;
          const preview = returnFocus.current
            ?.closest(".chat-layout")
            ?.querySelector<HTMLElement>("[data-chat-file-preview]");
          if (!preview) return;
          if (document.activeElement !== preview && preserveNewerFocus(event)) {
            return;
          }
          event.preventDefault();
          focusChatFilePreview(preview);
        }}
        aria-describedby={undefined}
      >
        {content}
      </SheetContent>
    </Sheet>
  ) : open ? (
    <aside
      id={id}
      data-chat-sidebar={drawerHost ? "drawer" : "rail"}
      data-file-preview-host={reviewingFile ? "" : undefined}
      data-mode={inspecting ? "inspector" : "details"}
      role={drawerHost ? "none" : undefined}
      aria-label={
        drawerHost
          ? undefined
          : inspecting
            ? "Artifact inspector"
            : "Chat details"
      }
    >
      {content}
    </aside>
  ) : null;
});
