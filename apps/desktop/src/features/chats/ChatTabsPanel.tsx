import {
  FileDiff,
  FileText,
  Globe,
  Image,
  Layers,
  LoaderCircle,
  Terminal,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { Kbd } from "@/components/ui/kbd";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { TooltipLayer } from "@/components/ui/tooltip";
import {
  ReviewBatchBar,
  type BesideTicketProps,
} from "@/features/chats/ChatArtifactInspector";
import { ChatFileStage } from "@/features/chats/ChatFileStage";
import {
  FloatingComposerPill,
  type InspectorComposerBridgeStore,
} from "@/features/chats/ChatFloatingComposer";
import { ChatGitInspectorBar } from "@/features/chats/ChatGitInspectorBar";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import { conversationFiles } from "@/features/chats/files";
import {
  createChatBrowserTarget,
  createChatTerminalTarget,
  focusChatFilePreview,
  type ChatFileTab,
  type ChatFileTabStore,
  type ChatFileTarget,
  type ChatTerminalTab,
} from "@/features/chats/chat-file-tabs";
import { PathRows } from "@/features/chats/chat-menus";
import {
  absolutePath,
  useChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { useChatClient, type ChatSnapshot } from "@/features/chats/client";
import {
  clearReviewComments,
  formatDiffReviewMessage,
  useDiffReviewComments,
} from "@/features/chats/diff-review-drafts";
import { draftOf } from "@/features/chats/drafts";
import { DocumentTabStage } from "@/features/tabs/DocumentTabStage";
import { TicketTabIcon } from "@/features/tabs/MainObjectTabsPanel";
import { TabsPanel, type TabsPanelItem } from "@/features/tabs/TabsPanel";
import { TabsPlusMenu } from "@/features/tabs/TabsPlusMenu";
import { RecordTabStage } from "@/features/tabs/RecordTabStage";
import { isEditablePanelTarget } from "@/features/tabs/tab-targets";
import { useOptionalMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import type { RecordTabTarget } from "@/features/tabs/record-tab-navigation";
import {
  BrowserTabView,
  type BrowserTabMetadataChange,
} from "@/features/tabs/browser";
import {
  TerminalTabIcon,
  TerminalTabMenuRows,
  TerminalTabView,
  notifyOwnerTerminalsChanged,
  terminalTabTooltip,
  type XtermHandleFactory,
} from "@/features/tabs/terminal";
import {
  readPersistedTerminalTabs,
  removePersistedTerminalTab,
  upsertPersistedTerminalTab,
} from "@/features/tabs/terminal-restore";
import { useBrowserClient, useBrowserSupported } from "@/lib/api/browser";
import {
  useTerminalClient,
  type MainObjectOwner,
  type TerminalInfo,
  type TerminalStatus,
} from "@/lib/api/terminal";
import { shortcutLabel } from "@/lib/shortcuts";

const TICKET_TAB_KEY = "__ticket__";

const CHAT_EDITABLE_EXTRAS = ".git-commit-drawer, .diff-comment-draft";

function isEditableChatPanelTarget(target: EventTarget | null): boolean {
  if (target instanceof Element && target.closest(".floating-composer-pill")) {
    // Inside the floating composer pill only real fields count, not its buttons or drawer.
    return Boolean(
      target.closest(
        'input, select, [contenteditable]:not([contenteditable="false"])',
      ),
    );
  }
  return isEditablePanelTarget(target, CHAT_EDITABLE_EXTRAS);
}

function tabIcon(
  tab: Exclude<ChatFileTab, { kind: "terminal" | "browser" }>,
  ticketStatusByRef: ReadonlyMap<string, string>,
) {
  switch (tab.kind) {
    case "diff":
      return <FileDiff size={15} />;
    case "image":
      return <Image size={15} />;
    case "output":
    case "background-task":
      return <Terminal size={15} />;
    case "record":
      if (tab.recordKind === "ticket") {
        const ref = tab.reference ?? tab.id;
        return (
          <TicketTabIcon
            reference={ref}
            fallbackStatus={ticketStatusByRef.get(ref)}
          />
        );
      }
      if (tab.recordKind === "plan") return <Layers size={15} />;
      return <FileText size={15} />;
    case "attachment":
    case "sent":
    case "document":
      return <FileText size={15} />;
  }
}

function toChatRecordTarget(
  target: RecordTabTarget,
): Extract<ChatFileTarget, { kind: "record" }> {
  if (target.recordKind === "ticket") {
    return {
      kind: "record",
      recordKind: "ticket",
      id: target.reference,
      reference: target.reference,
      title: target.title ?? target.reference,
    };
  }
  return {
    kind: "record",
    recordKind: "plan",
    id: target.id,
    title: target.title ?? "Plan",
  };
}

type TerminalRuntime = {
  status: TerminalStatus;
  commandFailed: boolean;
};

function diskPathForTab(tab: ChatFileTab, folder?: string): string | undefined {
  if (tab.kind === "diff" || tab.kind === "image") {
    return folder ? absolutePath(folder, tab.path) : tab.path;
  }
  return undefined;
}

/**
 * Right-hand Tabs panel for one Chat: hosts file previews, diffs, command
 * output, background task logs, interactive Terminals, and an optional
 * beside-Chat ticket tab.
 */
export function ChatTabsPanel({
  open,
  snapshot,
  store,
  width,
  canvasWidth,
  expanded,
  onWidthChange,
  onToggleExpand,
  besideTicket,
  allowFloatingComposer = false,
  canReview: canReviewProp,
  composerBridge,
  scrollPositionsRef: externalScrollPositionsRef,
  chooseTerminalFolder,
  createTerminalHandle,
  browserSupported: browserSupportedOverride,
  restoringTerminals = false,
  terminalStorage,
  newTabControl,
  emptyState,
}: {
  open: boolean;
  snapshot: ChatSnapshot;
  store: ChatFileTabStore;
  width: number;
  canvasWidth: number;
  expanded: boolean;
  onWidthChange: (width: number) => void;
  onToggleExpand: () => void;
  besideTicket?: BesideTicketProps | undefined;
  allowFloatingComposer?: boolean | undefined;
  canReview?: boolean | undefined;
  composerBridge?: InspectorComposerBridgeStore | undefined;
  scrollPositionsRef?: RefObject<Map<string, number>> | undefined;
  chooseTerminalFolder?: (() => Promise<string | null>) | undefined;
  createTerminalHandle?: XtermHandleFactory | undefined;
  browserSupported?: boolean | undefined;
  restoringTerminals?: boolean | undefined;
  terminalStorage?: Storage | undefined;
  newTabControl?: ReactNode | undefined;
  emptyState?: ReactNode | undefined;
}) {
  const client = useChatClient();
  const terminalClient = useTerminalClient();
  const browserClient = useBrowserClient();
  const detectedBrowserSupport = useBrowserSupported(
    browserClient,
    browserSupportedOverride === undefined,
  );
  const browserSupported = browserSupportedOverride ?? detectedBrowserSupport;
  const menuActions = useChatMenuActions();
  const mainTabs = useOptionalMainObjectTabs();
  const recordContext = mainTabs?.extensions.recordContext;
  const { chat } = snapshot;
  const owner = useMemo<MainObjectOwner>(
    () => ({ kind: "chat", id: chat.id }),
    [chat.id],
  );
  const tabState = useSyncExternalStore(store.subscribe, store.snapshot);
  const [panelEl, setPanelEl] = useState<HTMLElement | null>(null);
  const [terminalRuntime, setTerminalRuntime] = useState<
    Record<string, TerminalRuntime>
  >({});
  const [browserLoading, setBrowserLoading] = useState<Record<string, boolean>>(
    {},
  );
  const stageRef = useRef<HTMLDivElement>(null);
  const fallbackScrollPositions = useRef(new Map<string, number>());
  const scrollPositions = externalScrollPositionsRef ?? fallbackScrollPositions;

  const [ticketSelected, setTicketSelected] = useState(false);
  const [lastTicketRef, setLastTicketRef] = useState<string | null>(
    besideTicket?.reference ?? null,
  );
  const [lastSelectionVersion, setLastSelectionVersion] = useState(
    tabState.selectionVersion,
  );
  if ((besideTicket?.reference ?? null) !== lastTicketRef) {
    const nextRef = besideTicket?.reference ?? null;
    setLastTicketRef(nextRef);
    setTicketSelected(Boolean(nextRef));
  }
  if (tabState.selectionVersion !== lastSelectionVersion) {
    setLastSelectionVersion(tabState.selectionVersion);
    if (tabState.active !== null) {
      setTicketSelected(false);
    }
  }

  const closedBrowserKeysRef = useRef(new Set<string>());
  const prevBrowserTabsRef = useRef<readonly ChatFileTab[]>([]);

  const closeBackendTabs = useCallback(
    (closingTabs: readonly ChatFileTab[]) => {
      for (const tab of closingTabs) {
        if (tab.kind === "terminal") {
          removePersistedTerminalTab(owner, tab.terminalId, terminalStorage);
          if (tab.liveTerminalId) {
            void terminalClient
              .close(tab.liveTerminalId)
              .then(() => notifyOwnerTerminalsChanged(owner))
              .catch(() => {});
          }
        } else if (tab.kind === "browser") {
          closedBrowserKeysRef.current.add(tab.key);
          void browserClient.closeTab(tab.browserId).catch(() => {});
        }
      }
    },
    [browserClient, owner, terminalClient, terminalStorage],
  );

  // Close native child webviews for preview Browser tabs replaced by another clicked reference.
  useEffect(() => {
    const currentBrowserKeys = new Set(
      tabState.open
        .filter((tab) => tab.kind === "browser")
        .map((tab) => tab.key),
    );
    const evicted = prevBrowserTabsRef.current.filter(
      (tab) =>
        !currentBrowserKeys.has(tab.key) &&
        !closedBrowserKeysRef.current.has(tab.key),
    );
    for (const key of closedBrowserKeysRef.current) {
      if (!currentBrowserKeys.has(key)) {
        closedBrowserKeysRef.current.delete(key);
      }
    }
    prevBrowserTabsRef.current = tabState.open.filter(
      (tab) => tab.kind === "browser",
    );
    for (const tab of evicted) {
      if (tab.kind === "browser") {
        void browserClient.closeTab(tab.browserId).catch(() => {});
      }
    }
  }, [browserClient, tabState.open]);

  const openNewTerminal = useCallback(
    (folderOverride?: string) => {
      const target = createChatTerminalTarget({
        folderOverride,
        cwd: folderOverride ?? chat.folder.path,
      });
      setTicketSelected(false);
      store.open(target, undefined, { keep: true });
    },
    [chat.folder.path, store],
  );

  const openNewBrowser = useCallback(
    (url?: string) => {
      const target = createChatBrowserTarget({ url });
      setTicketSelected(false);
      store.open(target, undefined, { keep: true });
    },
    [store],
  );

  const handleBrowserTabChange = useCallback(
    (tabKey: string, change: BrowserTabMetadataChange) => {
      if (change.loading !== undefined) {
        setBrowserLoading((previous) =>
          previous[tabKey] === change.loading
            ? previous
            : { ...previous, [tabKey]: change.loading! },
        );
      }
      if (change.url !== undefined || change.title !== undefined) {
        store.updateBrowser(tabKey, {
          ...(change.url !== undefined && { url: change.url }),
          ...(change.title !== undefined && { title: change.title }),
        });
      }
    },
    [store],
  );

  const terminalOrderFor = useCallback(
    (tabKey: string) => {
      const terminals = store
        .snapshot()
        .open.filter((entry) => entry.kind === "terminal");
      const index = terminals.findIndex((entry) => entry.key === tabKey);
      return index >= 0 ? index : terminals.length;
    },
    [store],
  );

  const handleToggleTerminalHidden = useCallback(
    (tab: ChatTerminalTab) => {
      const nextHidden = !tab.hiddenFromAgents;
      store.updateTerminal(tab.key, { hiddenFromAgents: nextHidden });
      const folder = tab.cwd ?? tab.folderOverride ?? chat.folder.path;
      if (folder) {
        upsertPersistedTerminalTab(
          {
            owner,
            tabId: tab.terminalId,
            order: terminalOrderFor(tab.key),
            folder,
            title: tab.title,
            ...(tab.liveTerminalId
              ? { lastTerminalId: tab.liveTerminalId }
              : {}),
            ...(nextHidden ? { hiddenFromAgents: true } : {}),
          },
          terminalStorage,
        );
      }
      if (!tab.liveTerminalId) return;
      void terminalClient
        .setHidden(tab.liveTerminalId, nextHidden)
        .then((updated) => {
          store.updateTerminal(tab.key, {
            hiddenFromAgents: updated.hidden_from_agents,
          });
          if (updated.folder) {
            upsertPersistedTerminalTab(
              {
                owner,
                tabId: tab.terminalId,
                order: terminalOrderFor(tab.key),
                folder: updated.folder,
                title: updated.title || updated.shell_name || tab.title,
                lastTerminalId: updated.id,
                ...(updated.hidden_from_agents
                  ? { hiddenFromAgents: true }
                  : {}),
              },
              terminalStorage,
            );
          }
          notifyOwnerTerminalsChanged(owner);
        })
        .catch(() => {
          store.updateTerminal(tab.key, {
            hiddenFromAgents: Boolean(tab.hiddenFromAgents),
          });
        });
    },
    [
      chat.folder.path,
      owner,
      store,
      terminalClient,
      terminalOrderFor,
      terminalStorage,
    ],
  );

  const handleTerminalInfoChange = useCallback(
    (tab: ChatTerminalTab, info: TerminalInfo, commandFailed: boolean) => {
      const nextTitle = info.title || info.shell_name || tab.title;
      store.updateTerminal(tab.key, {
        liveTerminalId: info.id,
        title: nextTitle,
        cwd: info.folder,
        shellName: info.shell_name,
        hiddenFromAgents: info.hidden_from_agents,
      });
      if (info.folder) {
        upsertPersistedTerminalTab(
          {
            owner,
            tabId: tab.terminalId,
            order: terminalOrderFor(tab.key),
            folder: info.folder,
            title: nextTitle,
            lastTerminalId: info.id,
            ...(info.hidden_from_agents ? { hiddenFromAgents: true } : {}),
          },
          terminalStorage,
        );
      }
      setTerminalRuntime((previous) => {
        const current = previous[tab.key];
        const sameStatus =
          current?.status.kind === info.status.kind &&
          (current.status.kind !== "exited" ||
            info.status.kind !== "exited" ||
            current.status.code === info.status.code);
        if (sameStatus && current?.commandFailed === commandFailed) {
          return previous;
        }
        return {
          ...previous,
          [tab.key]: { status: info.status, commandFailed },
        };
      });
    },
    [owner, store, terminalOrderFor, terminalStorage],
  );

  const handleTerminalAutoClose = useCallback(
    (tab: ChatTerminalTab, terminalId: string) => {
      removePersistedTerminalTab(owner, tab.terminalId, terminalStorage);
      store.close(tab.key);
      void terminalClient
        .close(terminalId)
        .then(() => notifyOwnerTerminalsChanged(owner))
        .catch(() => {});
    },
    [owner, store, terminalClient, terminalStorage],
  );

  const canReview =
    canReviewProp ?? (chat.has_composer && chat.retention !== "trashed");
  const reviewComments = useDiffReviewComments(canReview ? chat.id : undefined);
  const hasReviewBar = canReview && reviewComments.length > 0;
  const showFloatingComposer =
    expanded && allowFloatingComposer && Boolean(composerBridge);

  const besideReference = besideTicket?.reference;
  const ticketStatusByRef = useMemo(() => {
    const map = new Map<string, string>();
    for (const link of chat.links ?? []) {
      if (link.kind === "ticket") {
        map.set(link.reference, link.status);
        map.set(link.id, link.status);
      }
    }
    return map;
  }, [chat.links]);
  const items = useMemo<TabsPanelItem[]>(() => {
    const list: TabsPanelItem[] = tabState.open.map((tab) => {
      if (tab.kind === "terminal") {
        const runtime = terminalRuntime[tab.key];
        const status = runtime?.status ?? { kind: "running" as const };
        const running = status.kind === "running";
        const failed =
          (status.kind === "exited" && status.code !== 0) ||
          Boolean(runtime?.commandFailed);
        const hidden = Boolean(tab.hiddenFromAgents);
        const folder = tab.cwd ?? tab.folderOverride ?? chat.folder.path;
        return {
          key: tab.key,
          title: tab.title,
          preview: false,
          icon: (
            <TerminalTabIcon
              running={running}
              failed={failed}
              hidden={hidden}
            />
          ),
          tooltip: terminalTabTooltip({
            title: tab.title,
            folder,
            hiddenFromAgents: hidden,
            running,
            failed,
          }),
          tooltipAlways: true,
          leadingContextMenu: () => (
            <TerminalTabMenuRows
              hidden={hidden}
              onToggleHidden={() => handleToggleTerminalHidden(tab)}
            />
          ),
        };
      }
      if (tab.kind === "browser") {
        const tooltip = [
          tab.title,
          tab.url && tab.url !== tab.title ? tab.url : "",
          tab.preview ? "Preview" : "",
        ]
          .filter(Boolean)
          .join(" · ");
        return {
          key: tab.key,
          title: tab.title,
          preview: tab.preview,
          icon: browserLoading[tab.key] ? (
            <LoaderCircle
              size={16}
              className="animate-spin"
              aria-hidden="true"
            />
          ) : (
            <Globe size={15} aria-hidden="true" />
          ),
          ...(tooltip && { tooltip, tooltipAlways: true }),
        };
      }
      const diskPath = diskPathForTab(tab, chat.folder.path);
      return {
        key: tab.key,
        title: tab.title,
        preview: tab.preview,
        icon: tabIcon(tab, ticketStatusByRef),
        ...(diskPath && {
          tooltip: diskPath,
          extraContextMenu: () => (
            <PathRows path={diskPath} actions={menuActions} />
          ),
        }),
      };
    });
    if (besideReference) {
      list.push({
        key: TICKET_TAB_KEY,
        title: besideReference,
        preview: false,
        icon: (
          <TicketTabIcon
            reference={besideReference}
            fallbackStatus={ticketStatusByRef.get(besideReference)}
          />
        ),
      });
    }
    return list;
  }, [
    tabState.open,
    terminalRuntime,
    browserLoading,
    besideReference,
    ticketStatusByRef,
    chat.folder.path,
    menuActions,
    handleToggleTerminalHidden,
  ]);

  const activeKey =
    ticketSelected && besideReference
      ? TICKET_TAB_KEY
      : (tabState.active ?? items[0]?.key ?? null);

  const closeBesideTicket = useEffectEvent(() =>
    besideTicket?.onClose("dismiss"),
  );
  useEffect(() => {
    if (!open || expanded || activeKey !== TICKET_TAB_KEY || !besideReference) {
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key !== "Escape" ||
        event.defaultPrevented ||
        event.isComposing ||
        event.repeat
      ) {
        return;
      }
      const target = event.target;
      if (
        target instanceof HTMLElement &&
        (target.isContentEditable ||
          target.closest(
            "input, textarea, select, [role=combobox], [role=menu], [role=dialog], [role=alertdialog], [data-slot=popover-content]",
          ))
      ) {
        return;
      }
      const overlay = document.querySelector(
        '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"]:not([data-state="closed"]), [role="menu"]:not([data-state="closed"]), [role="listbox"]:not([data-state="closed"]), [data-slot="popover-content"]:not([data-state="closed"]), [role="search"], [aria-label="Find in Chat"]',
      );
      if (overlay) return;
      event.preventDefault();
      closeBesideTicket();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, expanded, activeKey, besideReference]);

  const gitRefreshToken = useMemo(() => {
    const { files } = conversationFiles(snapshot.items);
    return [
      snapshot.items.length,
      chat.activity,
      ...files.map(
        ({ reportId, file }) =>
          `${reportId}:${file.open_path}:${file.added_lines ?? ""}:${file.removed_lines ?? ""}`,
      ),
    ].join("|");
  }, [snapshot.items, chat.activity]);

  const activeFileTab =
    activeKey && activeKey !== TICKET_TAB_KEY
      ? (tabState.open.find((tab) => tab.key === activeKey) ?? tabState.open[0])
      : undefined;

  const saveCurrentScroll = useCallback(() => {
    if (!activeKey || !stageRef.current) return;
    const scroller = stageRef.current.querySelector<HTMLElement>(
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .chat-stage-scroll, [data-tab-stage-active] .document-workspace[data-compact] > .document-main, [data-tab-stage-active] .record-tab-scroll",
    );
    if (scroller) {
      scrollPositions.current.set(activeKey, scroller.scrollTop);
    }
  }, [activeKey, scrollPositions]);

  useLayoutEffect(() => {
    if (!open || !activeKey || !stageRef.current) return;
    const saved = scrollPositions.current.get(activeKey);
    if (saved === undefined) return;
    const scroller = stageRef.current.querySelector<HTMLElement>(
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .chat-stage-scroll, [data-tab-stage-active] .document-workspace[data-compact] > .document-main, [data-tab-stage-active] .record-tab-scroll",
    );
    if (scroller) scroller.scrollTop = saved;
  }, [open, activeKey, scrollPositions]);

  const lastFocusedTab = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!open || !activeFileTab) {
      lastFocusedTab.current = null;
      return;
    }
    if (
      activeFileTab.kind === "terminal" ||
      activeFileTab.kind === "browser" ||
      activeFileTab.kind === "record"
    ) {
      return;
    }
    const token = `${activeFileTab.key}:${tabState.selectionVersion}`;
    if (lastFocusedTab.current === token) return;
    lastFocusedTab.current = token;
    const focused = document.activeElement;
    if (
      focused?.closest('[role="tablist"]') ||
      focused?.closest(".diff-file-switcher") ||
      focused?.closest(".floating-composer-pill") ||
      focused?.closest("[data-document-tab-stage]")
    ) {
      return;
    }
    if (activeFileTab.kind === "document") {
      stageRef.current
        ?.querySelector<HTMLElement>(
          "[data-tab-stage-active] [data-document-tab-stage]",
        )
        ?.focus({ preventScroll: true });
      return;
    }
    focusChatFilePreview(stageRef.current);
  }, [open, activeFileTab, tabState.selectionVersion]);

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
    const target = showFloatingComposer
      ? panelEl?.querySelector<HTMLTextAreaElement>(
          ".floating-composer-pill textarea",
        )
      : panelEl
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

  const handlePanelKeyDown = (event: ReactKeyboardEvent<HTMLElement>) => {
    if (
      expanded ||
      event.key !== "Escape" ||
      event.defaultPrevented ||
      event.nativeEvent.isComposing ||
      isEditableChatPanelTarget(event.target)
    ) {
      return;
    }
    const inspectorRoot = stageRef.current;
    if (!inspectorRoot) return;
    const escape = new CustomEvent("ticketd:inspector-escape", {
      cancelable: true,
    });
    if (!inspectorRoot.dispatchEvent(escape)) {
      event.preventDefault();
      event.stopPropagation();
    }
  };

  return (
    <TooltipLayer container={expanded ? panelEl : null}>
      <TabsPanel
        panelRef={setPanelEl}
        onKeyDown={handlePanelKeyDown}
        open={open}
        tabs={items}
        activeKey={activeKey}
        width={width}
        canvasWidth={canvasWidth}
        expanded={expanded}
        onToggleExpand={onToggleExpand}
        onResizeWidth={onWidthChange}
        newTabControl={
          newTabControl ?? (
            <TabsPlusMenu
              defaultFolder={chat.folder.path}
              chooseFolder={chooseTerminalFolder}
              onNewTerminal={openNewTerminal}
              onNewBrowser={
                browserSupported ? () => openNewBrowser() : undefined
              }
              browserSupported={browserSupported}
            />
          )
        }
        emptyState={
          emptyState ?? (
            <div className="tabs-empty-copy">
              <p className="tabs-empty-title">No tabs yet</p>
              <p className="tabs-empty-hint">
                <Kbd>{shortcutLabel("tabs-open-terminal")}</Kbd>
                <span>opens a Terminal</span>
              </p>
            </div>
          )
        }
        onSelectTab={(key) => {
          saveCurrentScroll();
          if (key === TICKET_TAB_KEY) {
            setTicketSelected(true);
            return;
          }
          setTicketSelected(false);
          store.select(key);
        }}
        onKeepTab={(key) => {
          if (key !== TICKET_TAB_KEY) store.keep(key);
        }}
        onCloseTab={(key) => {
          if (key === TICKET_TAB_KEY) {
            setTicketSelected(false);
            besideTicket?.onClose("dismiss");
            return;
          }
          const closing = tabState.open.filter((tab) => tab.key === key);
          closeBackendTabs(closing);
          store.close(key);
        }}
        onCloseOtherTabs={(key) => {
          if (key === TICKET_TAB_KEY) {
            closeBackendTabs(tabState.open);
            store.closeOthers(null);
            return;
          }
          if (besideTicket?.reference) besideTicket.onClose("dismiss");
          const closing = tabState.open.filter((tab) => tab.key !== key);
          closeBackendTabs(closing);
          store.closeOthers(key);
        }}
        onCloseTabsToRight={(key) => {
          if (key === TICKET_TAB_KEY) return;
          if (besideTicket?.reference) besideTicket.onClose("dismiss");
          const index = tabState.open.findIndex((tab) => tab.key === key);
          if (index >= 0) {
            closeBackendTabs(tabState.open.slice(index + 1));
          }
          store.closeToRight(key);
        }}
      >
        <div
          ref={stageRef}
          tabIndex={-1}
          className="chat-inspector flex min-h-0 flex-1 flex-col"
          data-chat-file-preview=""
          onScrollCapture={saveCurrentScroll}
        >
          {activeKey !== TICKET_TAB_KEY && activeFileTab?.kind === "diff" && (
            <ChatGitInspectorBar chat={chat} refreshToken={gitRefreshToken} />
          )}
          {activeKey === TICKET_TAB_KEY && besideTicket && (
            <ChatTicketPane
              embedded
              reference={besideTicket.reference}
              chatTitle={chat.title}
              projects={besideTicket.projects}
              plans={besideTicket.plans}
              onSelect={besideTicket.onSelect}
              onExpand={besideTicket.onExpand}
              onClose={besideTicket.onClose}
            />
          )}
          {open &&
            tabState.open.map((tab) => {
              const isTabActive =
                activeKey !== TICKET_TAB_KEY && activeFileTab?.key === tab.key;
              return (
                <div
                  key={tab.key}
                  className={
                    isTabActive ? "flex min-h-0 flex-1 flex-col" : "hidden"
                  }
                  data-tab-stage-active={isTabActive ? "" : undefined}
                  hidden={!isTabActive}
                  aria-hidden={!isTabActive || undefined}
                  inert={!isTabActive || undefined}
                  {...(tab.kind !== "sent" &&
                    tab.kind !== "image" && {
                      role: "region",
                      "aria-label": tab.title,
                    })}
                >
                  {tab.kind === "terminal" ? (
                    restoringTerminals &&
                    !tab.liveTerminalId &&
                    readPersistedTerminalTabs(owner, terminalStorage).some(
                      (saved) => saved.tabId === tab.terminalId,
                    ) ? (
                      <div
                        className="terminal-view"
                        data-terminal-restoring=""
                      />
                    ) : (
                      <TerminalTabView
                        owner={owner}
                        terminalId={tab.liveTerminalId}
                        folderOverride={tab.folderOverride}
                        initialFolder={tab.cwd ?? chat.folder.path}
                        initialShellName={tab.shellName}
                        initialHidden={tab.hiddenFromAgents}
                        hiddenFromAgents={tab.hiddenFromAgents}
                        active={isTabActive}
                        createHandle={createTerminalHandle}
                        onInfoChange={(info, commandFailed) =>
                          handleTerminalInfoChange(tab, info, commandFailed)
                        }
                        onAutoClose={(terminalId) =>
                          handleTerminalAutoClose(tab, terminalId)
                        }
                      />
                    )
                  ) : tab.kind === "browser" ? (
                    <BrowserTabView
                      tabId={tab.browserId}
                      owner={owner}
                      initialUrl={tab.url}
                      active={isTabActive}
                      browserSupported={browserSupported}
                      client={browserClient}
                      onOpenNewTab={(url) => openNewBrowser(url)}
                      onKeepPreview={() => store.keep(tab.key)}
                      onTabChange={(change) =>
                        handleBrowserTabChange(tab.key, change)
                      }
                    />
                  ) : tab.kind === "document" ||
                    (tab.kind === "record" && tab.recordKind === "document") ? (
                    <DocumentTabStage
                      documentId={tab.id}
                      title={tab.title}
                      active={isTabActive}
                      preview={tab.preview}
                      onKeepPreview={() => store.keep(tab.key)}
                      onTitleChange={(nextTitle) =>
                        store.updateTitle(tab.key, nextTitle)
                      }
                      onOpenDocument={(id, nextTitle) => {
                        setTicketSelected(false);
                        store.open({
                          kind: "document",
                          id,
                          title: nextTitle?.trim() || "Document",
                        });
                      }}
                      onClose={() => store.close(tab.key)}
                    />
                  ) : tab.kind === "record" ? (
                    <RecordTabStage
                      recordKind={tab.recordKind}
                      id={tab.id}
                      reference={tab.reference}
                      title={tab.title}
                      active={isTabActive}
                      preview={tab.preview}
                      projects={recordContext?.projects ?? []}
                      plans={recordContext?.plans ?? []}
                      onKeepPreview={() => store.keep(tab.key)}
                      onOpenRecordTab={(target, options) =>
                        store.open(
                          toChatRecordTarget(target),
                          undefined,
                          options?.keep ? { keep: true } : undefined,
                        )
                      }
                      onPromoteRecord={recordContext?.onPromoteRecord}
                      onUpdateTitle={(title) =>
                        store.updateTitle(tab.key, title)
                      }
                      onCloseTab={() => store.close(tab.key)}
                    />
                  ) : (
                    <ChatFileStage
                      chatId={chat.id}
                      tab={tab}
                      active={isTabActive}
                      canReview={canReview}
                    />
                  )}
                </div>
              );
            })}
          {showFloatingComposer && composerBridge && (
            <div className="inspect-floating-dock">
              <OverlayBoundary element={panelEl}>
                <FloatingComposerPill
                  key={chat.id}
                  snapshot={snapshot}
                  bridgeStore={composerBridge}
                />
              </OverlayBoundary>
            </div>
          )}
          {hasReviewBar && (
            <div className="inspect-footer">
              <ReviewBatchBar
                count={reviewComments.length}
                onClear={() => clearReviewComments(chat.id)}
                onSend={handleSendReview}
              />
            </div>
          )}
        </div>
      </TabsPanel>
    </TooltipLayer>
  );
}
