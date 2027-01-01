import {
  useCallback,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
  type RefObject,
} from "react";
import {
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  FileDiff,
  Image,
  Maximize2,
  Minimize2,
  Terminal,
  Ticket,
  X,
} from "@/lib/icons";
import { Tabs } from "radix-ui";
import { Button } from "@/components/ui/button";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip, TooltipLayer } from "@/components/ui/tooltip";
import { isPersistent } from "@/features/chats/background-task-words";
import { PathRows } from "@/features/chats/chat-menus";
import {
  absolutePath,
  useChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import {
  ChatFileStage,
  type QuickLookReadingPosition,
} from "@/features/chats/ChatFileStage";
import { ChatGitInspectorBar } from "@/features/chats/ChatGitInspectorBar";
import {
  FloatingComposerPill,
  type InspectorComposerBridgeStore,
} from "@/features/chats/ChatFloatingComposer";
import {
  clearReviewComments,
  formatDiffReviewMessage,
  useDiffReviewComments,
} from "@/features/chats/diff-review-drafts";
import { draftOf } from "@/features/chats/drafts";
import { conversationFiles, filterLinkedFiles } from "@/features/chats/files";
import {
  focusChatFilePreview,
  modeOfTab,
  turnChangesTarget,
  type InspectMode,
} from "@/features/chats/chat-file-tabs";
import {
  tabKey,
  type OwnerTabs,
  type TabTarget,
} from "@/features/tabs/owner-tabs";
import { useChatClient, type ChatSnapshot } from "@/features/chats/client";
import { InspectingChatId } from "@/features/tickets/navigation";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { useBackLayer } from "@/lib/back-layers";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import "./diff-review.css";

export type BesideTicketProps = {
  reference: string;
  projects: readonly Project[];
  plans: Plan[];
  onSelect: (reference: string) => void;
  onExpand: () => void;
  onClose: (reason?: "back" | "dismiss") => void;
};

const inspectorModeIcons = {
  changes: FileDiff,
  preview: Image,
  ticket: Ticket,
  tasklog: Terminal,
} satisfies Record<InspectMode, typeof FileDiff>;

function basename(path: string) {
  return path.split(/[/\\]/).at(-1) || path;
}

type SwitcherEntry = {
  key: string;
  label: string;
  full?: string;
  target: TabTarget;
};

function InspectorSwitcher({
  chatId,
  label,
  folder,
  entries,
  minItems,
  showTooltips,
  isSelected,
  onSelect,
}: {
  chatId: string;
  label: string;
  folder: string;
  entries: readonly SwitcherEntry[];
  minItems: number;
  showTooltips: boolean;
  isSelected: (target: TabTarget) => boolean;
  onSelect: (target: TabTarget) => void;
}) {
  const menu = useChatMenuActions(chatId);
  if (entries.length < minItems) return null;
  return (
    <div className="diff-file-switcher" role="group" aria-label={label}>
      {entries.map((entry) => {
        const selected = isSelected(entry.target);
        const button = (
          <button
            type="button"
            className="inspect-file-pill"
            aria-current={selected ? "true" : undefined}
            onClick={() => onSelect(entry.target)}
          >
            <span className="truncate">{entry.label}</span>
          </button>
        );
        const pill =
          showTooltips && entry.full ? (
            <Tooltip content={entry.full}>{button}</Tooltip>
          ) : (
            button
          );
        const path =
          entry.target.kind === "file" ||
          entry.target.kind === "diff" ||
          entry.target.kind === "image"
            ? absolutePath(folder, entry.target.path)
            : undefined;
        if (!path) {
          return showTooltips && entry.full ? (
            <Tooltip key={entry.key} content={entry.full}>
              {button}
            </Tooltip>
          ) : (
            <button
              key={entry.key}
              type="button"
              className="inspect-file-pill"
              aria-current={selected ? "true" : undefined}
              onClick={() => onSelect(entry.target)}
            >
              <span className="truncate">{entry.label}</span>
            </button>
          );
        }
        return (
          <ContextMenuTarget
            key={entry.key}
            label={`${entry.label} actions`}
            ring="chip"
            selected={selected}
            menu={() => <PathRows path={path} actions={menu} />}
          >
            {showTooltips && entry.full ? (
              <span className="inline-flex">{pill}</span>
            ) : (
              button
            )}
          </ContextMenuTarget>
        );
      })}
    </div>
  );
}

export function ReviewBatchBar({
  count,
  onClear,
  onSend,
}: {
  count: number;
  onClear: () => void;
  onSend: () => void;
}) {
  return (
    <div
      className="review-batch-bar"
      role="region"
      aria-label="Pending review comments"
    >
      <span className="review-batch-count">
        <span className="review-batch-count-full">
          {count} review {count === 1 ? "comment" : "comments"}
        </span>
        <span className="review-batch-count-compact">
          {count} {count === 1 ? "comment" : "comments"}
        </span>
      </span>
      <div className="review-batch-actions">
        <Button
          type="button"
          variant="secondary"
          size="control"
          onClick={onClear}
        >
          Clear
        </Button>
        <Button type="button" variant="default" size="control" onClick={onSend}>
          Send review
        </Button>
      </div>
    </div>
  );
}

export function ChatArtifactInspector({
  snapshot,
  conversation,
  store,
  workspace,
  besideTicket,
  compact,
  maximized,
  drawerHost,
  openedFromDetails,
  allowFloatingComposer,
  canReview: canReviewProp,
  composerBridge,
  selectedMode: controlledMode,
  onSelectMode,
  scrollPositionsRef,
  footer,
  onBackToDetails,
  onToggleMaximize,
  onClose,
  onSendReviewClose,
}: {
  snapshot: ChatSnapshot;
  conversation?: ReturnType<typeof conversationFiles>;
  store: OwnerTabs;
  workspace?: string | undefined;
  besideTicket?: BesideTicketProps | undefined;
  compact: boolean;
  maximized: boolean;
  drawerHost?: HTMLDivElement | null;
  openedFromDetails?: boolean;
  allowFloatingComposer?: boolean | undefined;
  canReview?: boolean | undefined;
  composerBridge?: InspectorComposerBridgeStore | undefined;
  selectedMode?: InspectMode | null | undefined;
  onSelectMode?: ((mode: InspectMode | null) => void) | undefined;
  scrollPositionsRef?: RefObject<Map<string, number>> | undefined;
  footer?: ReactNode | undefined;
  onBackToDetails: () => void;
  onToggleMaximize: () => void;
  onClose: () => void;
  onSendReviewClose?: (() => void) | undefined;
}) {
  const client = useChatClient();
  const { chat, items } = snapshot;
  const canReview =
    canReviewProp ?? (chat.has_composer && chat.retention !== "trashed");
  const reviewComments = useDiffReviewComments(canReview ? chat.id : undefined);
  const {
    open: openTabs,
    active,
    selectionVersion,
    messageFiles,
  } = useSyncExternalStore(store.subscribe, store.snapshot);
  const activeTab = useMemo(
    () =>
      active ? (openTabs.find((tab) => tab.key === active) ?? null) : null,
    [active, openTabs],
  );
  const { files, attachments, images, links } = useMemo(
    () => conversation ?? conversationFiles(items),
    [conversation, items],
  );
  const gitRefreshToken = useMemo(
    () =>
      [
        items.length,
        chat.activity,
        ...files.map(
          ({ reportId, file }) =>
            `${reportId}:${file.open_path}:${file.added_lines ?? ""}:${file.removed_lines ?? ""}`,
        ),
      ].join("|"),
    [chat.activity, files, items.length],
  );
  const linkedFiles = useMemo(
    () => filterLinkedFiles(links, images, workspace),
    [images, links, workspace],
  );
  const changeCandidates = useMemo(() => {
    const entries: {
      key: string;
      label: string;
      full: string;
      target: TabTarget;
    }[] = files.map(({ file, reportId, scope }) => ({
      key: file.open_path,
      label: basename(file.path),
      full: file.path,
      target: turnChangesTarget(reportId, scope, file.open_path),
    }));
    if (
      activeTab?.kind === "diff" &&
      !entries.some((entry) => entry.key === activeTab.path)
    ) {
      entries.push({
        key: activeTab.path,
        label: basename(activeTab.title),
        full: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, files]);
  const previewCandidates = useMemo(() => {
    const entries: {
      key: string;
      label: string;
      full: string;
      target: TabTarget;
    }[] = [
      ...attachments.map((file) => ({
        key: `sent:${file.id}`,
        label: file.name,
        full: file.name,
        target: { kind: "sent" as const, title: file.name, file },
      })),
      ...images.map((file) => ({
        key: `att:${file.id}`,
        label: file.display_name,
        full: file.display_name,
        target: {
          kind: "attachment" as const,
          title: file.display_name,
          target: { id: file.id, initial: file },
        },
      })),
      ...linkedFiles.map(([url, target]) => ({
        key: `link:${url}`,
        label: target.title,
        full: target.title,
        target,
      })),
    ];
    if (
      activeTab &&
      modeOfTab(activeTab) === "preview" &&
      !entries.some(
        (entry) =>
          (entry.target.kind === activeTab.kind &&
            entry.label === activeTab.title) ||
          (activeTab.kind === "sent" &&
            entry.key === `sent:${activeTab.file.id}`),
      )
    ) {
      entries.push({
        key: activeTab.key,
        label: activeTab.title,
        full: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, attachments, images, linkedFiles]);
  const taskCandidates = useMemo(() => {
    const entries: { key: string; label: string; target: TabTarget }[] =
      chat.background_tasks.map((task) => ({
        key: task.id,
        label: task.title,
        target: {
          kind: "background-task",
          taskId: task.id,
          title: task.title,
        },
      }));
    if (
      activeTab &&
      modeOfTab(activeTab) === "tasklog" &&
      activeTab.kind === "output"
    ) {
      entries.push({
        key: activeTab.key,
        label: activeTab.title,
        target: activeTab,
      });
    }
    return entries;
  }, [activeTab, chat.background_tasks]);

  const tabMode = modeOfTab(activeTab ?? undefined);
  const ticketRef = besideTicket?.reference ?? null;
  const linkedTicket = chat.links.find(
    (link) => link.kind === "ticket" && link.reference === ticketRef,
  );
  const [trackedTabKey, setTrackedTabKey] = useState<string | null>(
    activeTab?.key ?? null,
  );
  const [trackedSelectionVersion, setTrackedSelectionVersion] =
    useState<number>(selectionVersion);
  const [trackedTicketRef, setTrackedTicketRef] = useState<string | null>(
    ticketRef,
  );
  const [uncontrolledMode, setUncontrolledMode] = useState<InspectMode | null>(
    () => (ticketRef && !tabMode ? "ticket" : tabMode),
  );
  const isControlled =
    controlledMode !== undefined && onSelectMode !== undefined;
  const selectedMode = isControlled ? controlledMode : uncontrolledMode;
  if (
    !isControlled &&
    (trackedTabKey !== (activeTab?.key ?? null) ||
      trackedSelectionVersion !== selectionVersion)
  ) {
    setTrackedTabKey(activeTab?.key ?? null);
    setTrackedSelectionVersion(selectionVersion);
    if (tabMode) setUncontrolledMode(tabMode);
    else if (ticketRef) setUncontrolledMode("ticket");
  }
  if (!isControlled && trackedTicketRef !== ticketRef) {
    setTrackedTicketRef(ticketRef);
    if (ticketRef) setUncontrolledMode("ticket");
    else if (tabMode) setUncontrolledMode(tabMode);
  }
  const updateSelectedMode = (next: InspectMode | null) => {
    if (onSelectMode) onSelectMode(next);
    else setUncontrolledMode(next);
  };

  const availableModes = useMemo(() => {
    const modes: { id: InspectMode; label: string }[] = [];
    if (changeCandidates.length > 0 || tabMode === "changes") {
      modes.push({ id: "changes", label: "Changes" });
    }
    if (previewCandidates.length > 0 || tabMode === "preview") {
      modes.push({ id: "preview", label: "Preview" });
    }
    if (besideTicket) {
      modes.push({ id: "ticket", label: besideTicket.reference });
    }
    if (taskCandidates.length > 0 || tabMode === "tasklog") {
      modes.push({ id: "tasklog", label: "Task log" });
    }
    return modes;
  }, [
    besideTicket,
    changeCandidates.length,
    previewCandidates.length,
    tabMode,
    taskCandidates.length,
  ]);

  const activeMode: InspectMode =
    selectedMode && availableModes.some((mode) => mode.id === selectedMode)
      ? selectedMode
      : (availableModes[0]?.id ?? "preview");

  function switchMode(next: InspectMode) {
    updateSelectedMode(next);
    if (next === "ticket") return;
    if (next === "changes" && modeOfTab(activeTab ?? undefined) !== "changes") {
      const target =
        openTabs.find((tab) => modeOfTab(tab) === "changes") ??
        changeCandidates[0]?.target;
      if (target) store.open(target);
    } else if (
      next === "preview" &&
      modeOfTab(activeTab ?? undefined) !== "preview"
    ) {
      const target =
        openTabs.find((tab) => modeOfTab(tab) === "preview") ??
        previewCandidates[0]?.target;
      if (target) store.open(target);
    } else if (
      next === "tasklog" &&
      modeOfTab(activeTab ?? undefined) !== "tasklog"
    ) {
      const target =
        openTabs.find((tab) => modeOfTab(tab) === "tasklog") ??
        taskCandidates[0]?.target;
      if (target) store.open(target);
    }
  }

  const stageRef = useRef<HTMLDivElement>(null);
  const lastFocusedTab = useRef<string | null>(null);
  const [inspectorRoot, setInspectorRoot] = useState<HTMLDialogElement | null>(
    null,
  );
  const showFloatingComposer =
    (allowFloatingComposer ??
      (chat.has_composer && chat.retention !== "trashed")) &&
    maximized &&
    !compact;

  const stageTab =
    activeTab && modeOfTab(activeTab) === activeMode
      ? activeTab
      : activeMode === "changes"
        ? (openTabs.find((tab) => modeOfTab(tab) === "changes") ?? null)
        : activeMode === "preview"
          ? (openTabs.find((tab) => modeOfTab(tab) === "preview") ?? null)
          : activeMode === "tasklog"
            ? (openTabs.find((tab) => modeOfTab(tab) === "tasklog") ?? null)
            : null;

  const previewingFile = activeMode === "preview" && stageTab !== null;
  const [quickLook, setQuickLook] = useState(false);
  if (quickLook && !previewingFile) setQuickLook(false);
  useBackLayer(quickLook, () => setQuickLook(false));
  const previewControl = useRef<HTMLButtonElement>(null);
  const modalOpen = useRef(false);
  const wasQuickLook = useRef(false);
  const modal = quickLook || Boolean(drawerHost);
  const expanding = useRef(0);
  const readerPosition = useRef<QuickLookReadingPosition>(null);
  const returnPosition = useRef<{
    key: string;
    scroll: { element: HTMLElement; top: number; left: number }[];
  } | null>(null);

  async function expandFile() {
    const stage = stageRef.current;
    if (!stageTab || !stage) return;
    const expansion = ++expanding.current;
    const scrollers = stage.querySelectorAll<HTMLElement>(
      ".attachment-preview-stage, .attachment-report-viewport",
    );
    const position = {
      key: stageTab.key,
      scroll: [stage, ...scrollers].map((element) => ({
        element,
        top: element.scrollTop,
        left: element.scrollLeft,
      })),
    };
    await readerPosition.current?.capture();
    if (
      expanding.current !== expansion ||
      stageRef.current !== stage ||
      !stage.isConnected
    )
      return;
    returnPosition.current = position;
    setQuickLook(true);
  }

  useLayoutEffect(() => {
    if (!inspectorRoot || !drawerHost) return;
    function positionDrawer(panel: HTMLElement, host: HTMLElement) {
      const { top, right, bottom, left, width, height } =
        host.getBoundingClientRect();
      const zoom = host.offsetWidth ? width / host.offsetWidth || 1 : 1;
      panel.style.setProperty("--chat-drawer-top", `${top / zoom}px`);
      panel.style.setProperty(
        "--chat-drawer-right",
        `${(window.innerWidth - right) / zoom}px`,
      );
      panel.style.setProperty("--chat-drawer-width", `${width / zoom}px`);
      panel.style.setProperty("--chat-drawer-height", `${height / zoom}px`);
      panel.style.setProperty(
        "--chat-drawer-backdrop",
        `inset(${top}px ${window.innerWidth - right}px ${window.innerHeight - bottom}px ${left}px)`,
      );
    }
    const measure = () => positionDrawer(inspectorRoot, drawerHost);
    measure();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(drawerHost);
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [drawerHost, inspectorRoot]);

  useLayoutEffect(() => {
    if (!inspectorRoot) return;
    const toggledQuickLook = wasQuickLook.current !== quickLook;
    wasQuickLook.current = quickLook;
    if (modalOpen.current !== modal) {
      modalOpen.current = modal;
      const focused = document.activeElement;
      // Moving a connected iframe to a portal would restart its document.
      inspectorRoot.close();
      if (modal) inspectorRoot.showModal();
      else inspectorRoot.show();
      if (
        !toggledQuickLook &&
        focused instanceof HTMLElement &&
        inspectorRoot.contains(focused)
      )
        focused.focus({ preventScroll: true });
    }
    if (!toggledQuickLook) return;
    if (!quickLook) {
      const position = returnPosition.current;
      returnPosition.current = null;
      if (position && position.key === stageTab?.key) {
        for (const { element, top, left } of position.scroll) {
          element.scrollTop = top;
          element.scrollLeft = left;
        }
        readerPosition.current?.restore?.();
      }
    }
    previewControl.current?.focus({ preventScroll: true });
  }, [inspectorRoot, modal, quickLook, stageTab?.key]);

  const messageIndex = previewingFile
    ? messageFiles.findIndex((target) => tabKey(target) === stageTab.key)
    : -1;
  const previousFile = messageIndex > 0 ? messageFiles[messageIndex - 1] : null;
  const nextFile = messageIndex >= 0 ? messageFiles[messageIndex + 1] : null;

  const attachStage = useCallback(
    (element: HTMLDivElement | null) => {
      stageRef.current = element;
      if (!element || !stageTab) return;
      const saved = scrollPositionsRef?.current.get(stageTab.key);
      if (saved !== undefined) element.scrollTop = saved;
    },
    [scrollPositionsRef, stageTab],
  );
  useLayoutEffect(() => {
    if (activeMode === "ticket" || !stageTab) return;
    const saved = scrollPositionsRef?.current.get(stageTab.key);
    if (stageRef.current && saved !== undefined) {
      stageRef.current.scrollTop = saved;
    }
  }, [activeMode, scrollPositionsRef, stageTab]);

  useLayoutEffect(() => {
    if (activeMode === "ticket" || !activeTab) {
      lastFocusedTab.current = null;
      return;
    }
    if (lastFocusedTab.current === activeTab.key) return;
    lastFocusedTab.current = activeTab.key;
    const focused = document.activeElement;
    if (
      focused?.closest(".inspect-tabs") ||
      focused?.closest(".diff-file-switcher") ||
      focused?.closest(".inspect-file-navigation") ||
      focused?.closest(".floating-composer-pill")
    ) {
      return;
    }
    focusChatFilePreview(stageRef.current);
  }, [activeMode, activeTab]);

  const isTargetSelected = (target: TabTarget) => {
    if (!stageTab || target.kind !== stageTab.kind) return false;
    switch (target.kind) {
      case "diff":
        return stageTab.kind === "diff" && target.path === stageTab.path;
      case "turn-changes":
        return (
          stageTab.kind === "turn-changes" &&
          target.scope === stageTab.scope &&
          target.path === stageTab.path
        );
      case "sent":
        return stageTab.kind === "sent" && target.file.id === stageTab.file.id;
      case "image":
        return stageTab.kind === "image" && target.path === stageTab.path;
      case "pictures":
        return (
          stageTab.kind === "pictures" &&
          target.pictureId === stageTab.pictureId
        );
      case "background-task":
        return (
          stageTab.kind === "background-task" &&
          target.taskId === stageTab.taskId
        );
      case "output":
        return stageTab.kind === "output" && target.id === stageTab.id;
      case "document":
        return stageTab.kind === "document" && target.id === stageTab.id;
      case "record":
        return (
          stageTab.kind === "record" &&
          target.recordKind === stageTab.recordKind &&
          target.id === stageTab.id
        );
      case "terminal":
        return (
          stageTab.kind === "terminal" &&
          target.terminalId === stageTab.terminalId
        );
      case "chat":
        return stageTab.kind === "chat" && target.chatId === stageTab.chatId;
      case "browser":
        return (
          stageTab.kind === "browser" && target.browserId === stageTab.browserId
        );
      case "file":
        return stageTab.kind === "file" && target.path === stageTab.path;
      case "attachment":
        return (
          stageTab.kind === "attachment" &&
          ("uri" in target.target && "uri" in stageTab.target
            ? target.target.uri === stageTab.target.uri
            : "id" in target.target &&
              "id" in stageTab.target &&
              target.target.id === stageTab.target.id)
        );
    }
  };

  const handleSendReview = () => {
    const formatted = formatDiffReviewMessage(reviewComments);
    if (!formatted) return;
    const draft = draftOf(client, chat.id);
    const current = draft.snapshot();
    const trimmedBefore = current.text.trimEnd();
    const nextText = trimmedBefore
      ? `${trimmedBefore}\n\n${formatted}`
      : formatted;
    const nextTokens = trimmedBefore ? current.tokens : [];
    if (!draft.setText(nextText, nextTokens)) return;
    clearReviewComments(chat.id);
    if (compact && !showFloatingComposer && onSendReviewClose) {
      onSendReviewClose();
      return;
    }
    const target = showFloatingComposer
      ? inspectorRoot?.querySelector<HTMLTextAreaElement>(
          ".floating-composer-pill textarea",
        )
      : inspectorRoot
          ?.closest(".chat-layout")
          ?.querySelector<HTMLTextAreaElement>(
            ".chat-pane form.chat-composer textarea",
          );
    if (target && !target.closest("[inert], [hidden]")) {
      target.focus({ preventScroll: true });
      requestAnimationFrame(() => {
        if (document.activeElement === target) {
          target.setSelectionRange(target.value.length, target.value.length);
        }
      });
    }
  };
  const hasReviewBar = canReview && reviewComments.length > 0;

  function escapeInspector() {
    const escape = new CustomEvent("ticketd:inspector-escape", {
      cancelable: true,
    });
    if (!inspectorRoot?.dispatchEvent(escape)) return;
    if (quickLook) setQuickLook(false);
    else if (openedFromDetails) onBackToDetails();
    else onClose();
  }

  const inspector = (
    <dialog
      className="chat-inspector"
      ref={setInspectorRoot}
      open
      role={modal ? "dialog" : "region"}
      aria-label={
        quickLook
          ? `Quick Look: ${stageTab?.title}`
          : drawerHost
            ? "Artifact inspector"
            : "Artifact inspector reader"
      }
      aria-modal={modal || undefined}
      data-chat-file-drawer={drawerHost ? "" : undefined}
      data-chat-quick-look={quickLook ? "" : undefined}
      onCancel={(event) => {
        event.preventDefault();
        if (modal) escapeInspector();
      }}
      onKeyDown={(event) => {
        if (
          modal &&
          event.key === "Escape" &&
          !event.defaultPrevented &&
          !event.nativeEvent.isComposing
        ) {
          event.preventDefault();
          event.stopPropagation();
          if (
            event.target instanceof Element &&
            event.target.closest(
              'input, textarea, select, [contenteditable]:not([contenteditable="false"])',
            )
          )
            return;
          escapeInspector();
        }
      }}
      onClick={(event) => {
        if (!modal || event.target !== event.currentTarget) return;
        const { left, top, right, bottom } =
          event.currentTarget.getBoundingClientRect();
        if (
          event.clientX < left ||
          event.clientX > right ||
          event.clientY < top ||
          event.clientY > bottom
        ) {
          if (quickLook) setQuickLook(false);
          else onClose();
        }
      }}
    >
      <div className="detail-header inspect-header">
        {quickLook ? (
          <h2 className="min-w-0 truncate text-sm font-medium">
            {stageTab?.title}
          </h2>
        ) : (
          <button
            type="button"
            className="inspect-back-crumb"
            aria-label="Back to Chat details"
            onClick={onBackToDetails}
          >
            <ArrowLeft size={14} aria-hidden />
            <span>Chat details</span>
          </button>
        )}
        {!quickLook && previewingFile && (
          <span className="min-w-0 flex-1 truncate px-2 text-sm font-medium">
            {stageTab.title}
          </span>
        )}
        <div className="detail-actions">
          {previewingFile ? (
            <IconButton
              ref={previewControl}
              label={quickLook ? "Close Quick Look" : "Expand to Quick Look"}
              onClick={
                quickLook ? () => setQuickLook(false) : () => void expandFile()
              }
            >
              {quickLook ? <X aria-hidden /> : <Maximize2 aria-hidden />}
            </IconButton>
          ) : !compact ? (
            <IconButton
              label={maximized ? "Restore inspector" : "Maximize inspector"}
              aria-pressed={maximized}
              onClick={onToggleMaximize}
            >
              {maximized ? (
                <Minimize2 aria-hidden />
              ) : (
                <Maximize2 aria-hidden />
              )}
            </IconButton>
          ) : null}
          {!quickLook && (
            <IconButton label="Close Artifact inspector" onClick={onClose}>
              <X aria-hidden />
            </IconButton>
          )}
        </div>
      </div>
      <Tabs.Root
        className="inspect-tabs-root"
        activationMode="manual"
        value={activeMode}
        onValueChange={(next) => switchMode(next as InspectMode)}
      >
        <Tabs.List
          aria-label="Artifact inspector"
          className="inspect-tabs"
          hidden={quickLook}
        >
          {availableModes.map((mode) => {
            const Icon = inspectorModeIcons[mode.id];
            const monitoring =
              mode.id === "tasklog" &&
              chat.background_tasks.some(
                (task) => task.state === "running" && isPersistent(task),
              );
            return (
              <Tabs.Trigger
                key={mode.id}
                value={mode.id}
                className="inspect-tab"
              >
                {monitoring ? (
                  <StatusDot tone="monitoring" size={6} />
                ) : mode.id === "ticket" && linkedTicket?.kind === "ticket" ? (
                  <StatusIcon
                    status={linkedTicket.status}
                    own={linkedTicket.project_status}
                    size={14}
                    decorative
                  />
                ) : (
                  <Icon aria-hidden />
                )}
                {mode.label}
              </Tabs.Trigger>
            );
          })}
        </Tabs.List>
        {activeMode === "changes" && (
          <ChatGitInspectorBar
            chat={chat}
            refreshToken={gitRefreshToken}
            fileSwitcher={
              <InspectorSwitcher
                chatId={chat.id}
                label="Changed files"
                folder={chat.folder.path}
                entries={changeCandidates}
                minItems={1}
                showTooltips
                isSelected={isTargetSelected}
                onSelect={(target) => store.open(target)}
              />
            }
          />
        )}
        {activeMode === "preview" && !quickLook && (
          <InspectorSwitcher
            chatId={chat.id}
            label="Preview files"
            folder={chat.folder.path}
            entries={previewCandidates}
            minItems={2}
            showTooltips
            isSelected={isTargetSelected}
            onSelect={(target) => store.open(target)}
          />
        )}
        {activeMode === "tasklog" && (
          <InspectorSwitcher
            chatId={chat.id}
            label="Background tasks"
            folder={chat.folder.path}
            entries={taskCandidates}
            minItems={2}
            showTooltips={false}
            isSelected={isTargetSelected}
            onSelect={(target) => store.open(target)}
          />
        )}
        <Tabs.Content value={activeMode} className="inspect-stage">
          {activeMode === "ticket" && besideTicket ? (
            <InspectingChatId.Provider value={chat.id}>
              <ChatTicketPane
                reference={besideTicket.reference}
                chatTitle={chat.title}
                projects={besideTicket.projects}
                plans={besideTicket.plans}
                embedded
                onSelect={besideTicket.onSelect}
                onExpand={besideTicket.onExpand}
                onClose={besideTicket.onClose}
              />
            </InspectingChatId.Provider>
          ) : (
            openTabs.map((tab) => {
              const isStageActive = stageTab?.key === tab.key;
              return (
                <div
                  key={tab.key}
                  ref={isStageActive ? attachStage : undefined}
                  className="inspect-stage-scroll"
                  data-chat-file-preview={isStageActive ? "" : undefined}
                  hidden={!isStageActive}
                  aria-hidden={!isStageActive || undefined}
                  inert={!isStageActive}
                  tabIndex={-1}
                  onScroll={(event) => {
                    scrollPositionsRef?.current.set(
                      tab.key,
                      event.currentTarget.scrollTop,
                    );
                  }}
                  {...(tab.kind !== "sent" &&
                    tab.kind !== "image" && {
                      role: "region",
                      "aria-label": tab.title,
                    })}
                >
                  <ChatFileStage
                    chatId={chat.id}
                    tab={tab}
                    active={isStageActive}
                    working={chat.activity === "working"}
                    canReview={canReview}
                    quickLook={quickLook && isStageActive}
                    readingPosition={isStageActive ? readerPosition : undefined}
                  />
                </div>
              );
            })
          )}
        </Tabs.Content>
      </Tabs.Root>
      {messageIndex >= 0 && messageFiles.length > 1 && (
        <div
          className="inspect-file-navigation flex items-center gap-1 border-t border-(--group-hairline) px-2 py-1"
          role="group"
          aria-label="Files in this message"
        >
          <IconButton
            label="Previous file"
            disabled={!previousFile}
            onClick={() => previousFile && store.open(previousFile)}
          >
            <ChevronLeft aria-hidden />
          </IconButton>
          <span aria-live="polite" className="text-muted-foreground">
            {messageIndex + 1} of {messageFiles.length}
          </span>
          <IconButton
            label="Next file"
            disabled={!nextFile}
            onClick={() => nextFile && store.open(nextFile)}
          >
            <ChevronRight aria-hidden />
          </IconButton>
        </div>
      )}
      {showFloatingComposer && !quickLook && (
        <div className="inspect-floating-dock">
          <OverlayBoundary element={inspectorRoot}>
            <FloatingComposerPill
              key={chat.id}
              snapshot={snapshot}
              bridgeStore={composerBridge}
            />
          </OverlayBoundary>
        </div>
      )}
      {!quickLook && (hasReviewBar || footer) && (
        <div className="inspect-footer">
          {hasReviewBar && (
            <ReviewBatchBar
              count={reviewComments.length}
              onClear={() => clearReviewComments(chat.id)}
              onSend={handleSendReview}
            />
          )}
          {footer}
        </div>
      )}
    </dialog>
  );
  return (
    <TooltipLayer container={modal ? inspectorRoot : null}>
      {inspector}
    </TooltipLayer>
  );
}
