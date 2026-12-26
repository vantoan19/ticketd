import { ChatSavedArtifacts } from "@/features/artifacts/chat/ChatSavedArtifacts";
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
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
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
  type ChatSnapshot,
  type LinkedRecord,
} from "@/features/chats/client";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  firstLinks,
  orderedLinks,
  duration,
  folderLabel,
  lineCount,
} from "@/features/chats/model";
import { cutName } from "@/features/chats/files";
import {
  fileCounts,
  fileKind,
  fileLabel,
  runningPlan,
  tokens,
} from "@/features/chats/reports";
import {
  SubAgentTree,
  type AgentTreeState,
} from "@/features/chats/SubAgentTree";
import { useNow } from "@/features/chats/use-now";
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
  type InspectMode,
  type OpenChatFile,
} from "./chat-file-tabs";
import {
  tabKey,
  type OwnerTabs,
  type TabTarget,
} from "@/features/tabs/owner-tabs";
import { conversationFiles, filterLinkedFiles } from "./files";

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

function WorkerContext({
  branch,
  harness,
}: {
  branch: AgentBranch;
  harness: ChatSnapshot["chat"]["harness"];
}) {
  const { agent, depth } = branch;
  const now = useNow(agent.status === "running");
  const started = Date.parse(agent.started_at);
  const ended =
    agent.status === "running" ? now : Date.parse(agent.ended_at ?? "");
  const elapsed = Number.isFinite(ended - started)
    ? duration(Math.max(0, ended - started))
    : undefined;
  return (
    <div
      className="rail-row"
      data-static=""
      role="group"
      aria-label="Sub-agent context"
    >
      <span className="rail-row-icon" aria-hidden="true">
        <HarnessMark
          harness={harness.id}
          {...(harness.mark_id && { markId: harness.mark_id })}
          name={harness.name}
          decorative
        />
      </span>
      <span className="rail-row-label truncate">
        {agent.capabilities.model && agent.model ? agent.model : harness.name}
      </span>
      <span className="rail-row-meta">
        L{depth}
        {elapsed && ` · ${elapsed}`}
      </span>
    </div>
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
  beforeOpenTicket,
  onClosePopover,
  onRemove,
}: {
  record: LinkedRecord;
  /** Says a ticket's title beside its ID: with more than one ticket. */
  named: boolean;
  beside: string | null;
  backLabel: string;
  beforeOpenTicket: (reference: string) => void;
  onClosePopover?: (() => void) | undefined;
  onRemove?: ((record: LinkedRecord) => void) | undefined;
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
      <StatusIcon status={record.status} size={14} decorative />
    ) : record.kind === "project" ? (
      <ProjectIcon project={record} />
    ) : record.kind === "plan" ? (
      <Layers size={14} aria-hidden />
    ) : (
      <FileText size={14} aria-hidden />
    );
  // A ticket is named by its ID, the rest by title. Only a
  // Document's source ticket stays as a note.
  const rightMeta =
    record.kind === "document" ? record.origin_ticket?.trim() : undefined;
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
      ? `${record.reference} ${record.title}`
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
        type="button"
        className="rail-row"
        aria-label={`Open ${name}`}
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
          <span className="rail-row-meta" data-mono="">
            {rightMeta}
          </span>
        )}
      </button>
    </ContextMenuTarget>
  );
});

export function RightChatSidebar({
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
  const { status: gitStatus } = useChatGitStatus(chat);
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
    () => conversationFiles(items, visible),
    [items, visible],
  );
  const { files, attachments, images, links } = conversation;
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
  const [allFiles, setAllFiles] = useState(false);
  const [allLinks, setAllLinks] = useState(false);
  const names = files.map(({ file }) => baseName(file.path));
  const sharedNames = new Set(
    names.filter((name, index) => names.indexOf(name) !== index),
  );
  const fileCount =
    files.length + attachments.length + images.length + linkedFiles.length;
  const previewFromDrawer = useRef(false);
  const openPreview = (file: TabTarget, opener?: HTMLElement) => {
    previewFromDrawer.current = drawerHost !== null;
    onPreview(file, opener);
  };
  const plan = runningPlan(items);
  const hasPlan = !!plan?.steps.length;
  const currentStep =
    plan?.steps.find((step) => step.status === "in_progress") ??
    plan?.steps.find((step) => step.status !== "completed");
  const worker = selected ? selectedBranch(branches, selected) : undefined;
  // The Plan section above covers a Plan the Chat is running.
  const contextRecords =
    plan && hasPlan
      ? chat.links.filter((record) => record.kind !== "plan")
      : chat.links;
  const shownRecords = firstLinks(orderedLinks(contextRecords), allLinks);
  const namedTickets =
    contextRecords.filter((record) => record.kind === "ticket").length > 1;
  const hasContext = !!(
    worker ||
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
  const statusLine = useStatusLine();
  const menu = useChatMenuActions();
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
                className="font-medium"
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
          {fileCount > 0 && (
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
                <span className="rail-section-meta">{fileCount}</span>
              </button>
              {filesOpen && (
                <ul id={filesListId} className="rail-list">
                  {firstRows(
                    [
                      ...files.map(({ file, reportId }) => {
                        const diffTarget: TabTarget = {
                          kind: "diff",
                          path: file.open_path,
                          title: fileTabTitle(file.path),
                          ...(reportId && { toolId: reportId }),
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
                                    {cutName(baseName(file.path))}
                                    {sharedNames.has(baseName(file.path)) && (
                                      <span className="rail-row-folder">
                                        {file.path.split(/[/\\]/).at(-2)}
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
                      ...attachments.map((file) => {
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
                      ...images.map((file) => {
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
                      ...linkedFiles.map(([key, file]) => {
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
          <ChatSavedArtifacts chatId={chat.id} />
          {plan && hasPlan && planCounts && (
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
          {hasContext && (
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
                  {worker && (
                    <WorkerContext branch={worker} harness={chat.harness} />
                  )}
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
}
