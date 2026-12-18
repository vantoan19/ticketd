import { FileDiff, FileText, Image, Terminal, Ticket } from "lucide-react";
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
  focusChatFilePreview,
  type ChatFileTab,
  type ChatFileTabStore,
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
import { TabsPanel, type TabsPanelItem } from "@/features/tabs/TabsPanel";

const TICKET_TAB_KEY = "__ticket__";

function isEditablePanelTarget(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  if (target.closest(".floating-composer-pill")) {
    return Boolean(
      target.closest(
        'input, select, [contenteditable]:not([contenteditable="false"])',
      ),
    );
  }
  return Boolean(
    target.closest(
      'input, textarea, select, [contenteditable]:not([contenteditable="false"]), .git-commit-drawer, .diff-comment-draft',
    ),
  );
}

function tabIcon(kind: ChatFileTab["kind"]) {
  switch (kind) {
    case "diff":
      return <FileDiff size={13} />;
    case "image":
      return <Image size={13} />;
    case "output":
    case "background-task":
      return <Terminal size={13} />;
    case "attachment":
    case "sent":
      return <FileText size={13} />;
  }
}

function diskPathForTab(tab: ChatFileTab, folder?: string): string | undefined {
  if (tab.kind === "diff" || tab.kind === "image") {
    return folder ? absolutePath(folder, tab.path) : tab.path;
  }
  return undefined;
}

/**
 * Right-hand Tabs panel for one Chat: hosts file previews, diffs, command
 * output, background task logs, and an optional beside-Chat ticket tab.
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
  newTabControl?: ReactNode | undefined;
  emptyState?: ReactNode | undefined;
}) {
  const client = useChatClient();
  const menuActions = useChatMenuActions();
  const { chat } = snapshot;
  const tabState = useSyncExternalStore(store.subscribe, store.snapshot);
  const [panelEl, setPanelEl] = useState<HTMLElement | null>(null);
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

  const canReview =
    canReviewProp ?? (chat.has_composer && chat.retention !== "trashed");
  const reviewComments = useDiffReviewComments(canReview ? chat.id : undefined);
  const hasReviewBar = canReview && reviewComments.length > 0;
  const showFloatingComposer =
    expanded && allowFloatingComposer && Boolean(composerBridge);

  const besideReference = besideTicket?.reference;
  const items = useMemo<TabsPanelItem[]>(() => {
    const list: TabsPanelItem[] = tabState.open.map((tab) => {
      const diskPath = diskPathForTab(tab, chat.folder.path);
      return {
        key: tab.key,
        title: tab.title,
        preview: tab.preview,
        icon: tabIcon(tab.kind),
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
        icon: <Ticket size={13} />,
      });
    }
    return list;
  }, [tabState.open, besideReference, chat.folder.path, menuActions]);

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
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .chat-stage-scroll",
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
      "[data-tab-stage-active] .attachment-preview-stage, [data-tab-stage-active] .chat-stage-scroll",
    );
    if (scroller) scroller.scrollTop = saved;
  }, [open, activeKey, scrollPositions]);

  const lastFocusedTab = useRef<string | null>(null);
  useLayoutEffect(() => {
    if (!open || !activeFileTab) {
      lastFocusedTab.current = null;
      return;
    }
    const token = `${activeFileTab.key}:${tabState.selectionVersion}`;
    if (lastFocusedTab.current === token) return;
    lastFocusedTab.current = token;
    const focused = document.activeElement;
    if (
      focused?.closest('[role="tablist"]') ||
      focused?.closest(".diff-file-switcher") ||
      focused?.closest(".floating-composer-pill")
    ) {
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
      isEditablePanelTarget(event.target)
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
        {...(newTabControl !== undefined && { newTabControl })}
        {...(emptyState !== undefined && { emptyState })}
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
          store.close(key);
        }}
        onCloseOtherTabs={(key) => {
          if (key === TICKET_TAB_KEY) {
            store.closeOthers(null);
            return;
          }
          if (besideTicket?.reference) besideTicket.onClose("dismiss");
          store.closeOthers(key);
        }}
        onCloseTabsToRight={(key) => {
          if (key === TICKET_TAB_KEY) return;
          if (besideTicket?.reference) besideTicket.onClose("dismiss");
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
                  <ChatFileStage
                    chatId={chat.id}
                    tab={tab}
                    active={isTabActive}
                    canReview={canReview}
                  />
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
