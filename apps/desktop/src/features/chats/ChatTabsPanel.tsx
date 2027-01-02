import { DesktopIcon } from "@/components/ui/desktop-icon";
import "@/features/chats/chats.css";
import {
  memo,
  Suspense,
  useContext,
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
import { OutOfSight } from "@/lib/back-layers";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { TooltipLayer } from "@/components/ui/tooltip";
import { type BesideTicketProps } from "@/features/chats/ChatArtifactInspector";
import { ChatFileStage } from "@/features/chats/ChatFileStage";
import {
  FloatingComposerPill,
  type InspectorComposerBridgeStore,
} from "@/features/chats/ChatFloatingComposer";
import { ChatGitInspectorBar } from "@/features/chats/ChatGitInspectorBar";
import { ChatTicketPane } from "@/features/chats/ChatTicketPane";
import { conversationFiles } from "@/features/chats/files";
import { focusChatFilePreview } from "@/features/chats/chat-file-tabs";
import { PathRows } from "@/features/chats/chat-menus";
import {
  absolutePath,
  useChatMenuActions,
} from "@/features/chats/chat-menu-actions";
import { useChatClient, type ChatSnapshot } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { openArtifactTab } from "@/features/artifacts/chat/open-artifact-tab";
import { BesideChatContext } from "@/features/artifacts/design/comments/beside";
import { DocumentTabStage } from "@/features/tabs/DocumentTabStage";
import {
  TicketListName,
  TicketTabIcon,
  type TicketTabStatus,
} from "@/features/tabs/MainObjectTabsPanel";
import { ReadsContext } from "@/lib/workspace-reads/reads-context";
import { TabsPanel, type TabsPanelItem } from "@/features/tabs/TabsPanel";
import { LazyRecordTabStage as RecordTabStage } from "@/features/tabs/LazyRecordTabStage";
import {
  ArtifactTabIcon,
  DesignTabIcon,
} from "@/features/artifacts/chat/ArtifactTabIcon";
import { pinned } from "@/features/artifacts/chat/pinned-tab";
import { isEditablePanelTarget } from "@/features/tabs/tab-targets";
import { useOptionalMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import type { RecordTabTarget } from "@/features/tabs/record-tab-navigation";
import { useStatusLine } from "@/components/ui/use-status-line";
import { NewDesignRow } from "@/features/artifacts/new-design/NewDesignRow";
import { NewDesignStage } from "@/features/artifacts/new-design/NewDesignStage";
import {
  NOTHING_MADE,
  useNewDesignClosed,
} from "@/features/artifacts/new-design/new-design-tab";
import {
  retitled,
  type MainObjectOwner,
  type OwnerTab,
  type OwnerTabs,
  type TabTarget,
} from "@/features/tabs/owner-tabs";
import {
  useOwnerTabsRuntime,
  type OwnerTabsRuntimeOptions,
} from "@/features/tabs/owner-tabs-runtime";
import { ChatPictureGallery } from "./ChatPictureGallery";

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
  tab: Exclude<OwnerTab, { kind: "terminal" | "browser" }>,
  ticketStatusByRef: ReadonlyMap<string, TicketTabStatus>,
) {
  switch (tab.kind) {
    case "diff":
    case "turn-changes":
    case "pull-request":
      return <DesktopIcon name="FileDiff" size={15} />;
    case "new-design":
      return <DesignTabIcon />;
    case "image":
    case "pictures":
      return <DesktopIcon name="Image" size={15} />;
    case "output":
    case "background-task":
      return <DesktopIcon name="Terminal" size={15} />;
    case "record":
      if (tab.recordKind === "artifact") return <ArtifactTabIcon id={tab.id} />;
      if (tab.recordKind === "ticket") {
        const ref = tab.reference ?? tab.id;
        return (
          <TicketTabIcon
            reference={ref}
            fallbackStatus={ticketStatusByRef.get(ref)}
          />
        );
      }
      if (tab.recordKind === "plan")
        return <DesktopIcon name="Layers" size={15} />;
      return <DesktopIcon name="FileText" size={15} />;
    case "file":
    case "attachment":
    case "sent":
    case "document":
      return <DesktopIcon name="FileText" size={15} />;
  }
}

function toChatRecordTarget(
  target: RecordTabTarget,
): Extract<TabTarget, { kind: "record" }> {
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

function diskPathForTab(tab: OwnerTab, folder?: string): string | undefined {
  if (tab.kind === "file" || tab.kind === "diff" || tab.kind === "image") {
    return folder ? absolutePath(folder, tab.path) : tab.path;
  }
  return undefined;
}

/**
 * Right-hand Tabs panel for one Chat: hosts file previews, diffs, command
 * output, background task logs, interactive Terminals, and an optional
 * beside-Chat ticket tab.
 */
export const ChatTabsPanel = memo(function ChatTabsPanel({
  open,
  hidden = false,
  snapshot,
  store,
  width,
  canvasWidth,
  minMainWidth,
  onDesignSaved,
  expanded,
  returnTo,
  onWidthChange,
  onToggleExpand,
  onCloseTab = store.close,
  onShowReviewDraft,
  onShowPictureStep,
  onLoadEarlier,
  loadingEarlier,
  besideTicket,
  allowFloatingComposer = false,
  canReview: canReviewProp,
  composerBridge,
  scrollPositionsRef: externalScrollPositionsRef,
  chooseTerminalFolder,
  createTerminalHandle,
  browserSupported,
  newTabControl,
  emptyState,
}: {
  open: boolean;
  hidden?: boolean | undefined;
  snapshot: ChatSnapshot;
  store: OwnerTabs;
  width: number;
  canvasWidth: number;
  minMainWidth?: number | undefined;
  onDesignSaved?: (id: string) => void;
  expanded: boolean;
  returnTo?: string | undefined;
  onWidthChange: (width: number) => void;
  onToggleExpand: () => void;
  onCloseTab?: (key: string) => void;
  onShowReviewDraft?: (() => void) | undefined;
  onShowPictureStep?:
    ((step: string, owner: string | null) => void) | undefined;
  besideTicket?: BesideTicketProps | undefined;
  onLoadEarlier?: (() => void) | undefined;
  loadingEarlier?: boolean | undefined;
  allowFloatingComposer?: boolean | undefined;
  canReview?: boolean | undefined;
  composerBridge?: InspectorComposerBridgeStore | undefined;
  scrollPositionsRef?: RefObject<Map<string, number>> | undefined;
  chooseTerminalFolder?: OwnerTabsRuntimeOptions["chooseTerminalFolder"];
  createTerminalHandle?: OwnerTabsRuntimeOptions["createTerminalHandle"];
  browserSupported?: boolean | undefined;
  newTabControl?: ReactNode | undefined;
  emptyState?: ReactNode | undefined;
}) {
  const client = useChatClient();
  const menuActions = useChatMenuActions(snapshot.chat.id);
  const mainTabs = useOptionalMainObjectTabs();
  const recordContext = mainTabs?.extensions.recordContext;
  const { chat } = snapshot;
  const besideChat = useMemo(
    () => ({ chatId: chat.id, box: draftOf(client, chat.id) }),
    [client, chat.id],
  );
  const owner = useMemo<MainObjectOwner>(
    () => ({ kind: "chat", id: chat.id }),
    [chat.id],
  );
  const statusLine = useStatusLine();
  const hasReads = useContext(ReadsContext) !== null;
  useNewDesignClosed(store, () => statusLine.show({ message: NOTHING_MADE }));
  const newDesign =
    hasReads && chat.has_composer && chat.retention !== "trashed" ? (
      <NewDesignRow chatId={chat.id} store={store} />
    ) : undefined;
  const runtime = useOwnerTabsRuntime({
    owner,
    store,
    plusRows: newDesign,
    defaultFolder: chat.folder.path,
    options: { chooseTerminalFolder, createTerminalHandle, browserSupported },
  });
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
  const showFloatingComposer =
    expanded && allowFloatingComposer && Boolean(composerBridge);

  const besideReference = besideTicket?.reference;
  const ticketStatusByRef = useMemo(() => {
    const map = new Map<string, TicketTabStatus>();
    for (const link of chat.links ?? []) {
      if (link.kind === "ticket") {
        map.set(link.reference, link);
        map.set(link.id, link);
      }
    }
    return map;
  }, [chat.links]);
  const { tabItem, unsaved, setTabUnsaved } = runtime;
  const items = useMemo<TabsPanelItem[]>(() => {
    const list: TabsPanelItem[] = tabState.open.map((tab) => {
      const special = tabItem(tab);
      if (special) {
        return {
          key: tab.key,
          title: tab.title,
          preview: tab.preview,
          ...special,
        };
      }
      if (tab.kind === "terminal" || tab.kind === "browser") {
        return { key: tab.key, title: tab.title, preview: tab.preview };
      }
      const diskPath = diskPathForTab(tab, chat.folder.path);
      return {
        key: tab.key,
        title: tab.title,
        preview: tab.preview,
        icon: tabIcon(tab, ticketStatusByRef),
        describeIcon: tab.kind === "record" && tab.recordKind === "ticket",
        ...(unsaved[tab.key] && { mark: "unsaved" as const }),
        ...(tab.kind === "record" &&
          tab.recordKind === "ticket" &&
          hasReads && {
            listName: <TicketListName reference={tab.reference ?? tab.id} />,
          }),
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
        describeIcon: true,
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
    tabItem,
    unsaved,
    hasReads,
    besideReference,
    ticketStatusByRef,
    chat.folder.path,
    menuActions,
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

  const activeFileTab =
    activeKey && activeKey !== TICKET_TAB_KEY
      ? (tabState.open.find((tab) => tab.key === activeKey) ?? tabState.open[0])
      : undefined;

  const showGitInspector =
    open &&
    activeKey !== TICKET_TAB_KEY &&
    (activeFileTab?.kind === "diff" || activeFileTab?.kind === "turn-changes");

  const gitRefreshToken = useMemo(() => {
    if (!showGitInspector) return "";
    const { files } = conversationFiles(snapshot.items, false);
    return [
      snapshot.items.length,
      chat.activity,
      ...files.map(
        ({ reportId, file }) =>
          `${reportId}:${file.open_path}:${file.added_lines ?? ""}:${file.removed_lines ?? ""}`,
      ),
    ].join("|");
  }, [showGitInspector, snapshot.items, chat.activity]);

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
    if (!open || hidden || !activeFileTab) {
      lastFocusedTab.current = null;
      return;
    }
    if (
      activeFileTab.kind === "terminal" ||
      activeFileTab.kind === "browser" ||
      activeFileTab.kind === "record" ||
      activeFileTab.kind === "new-design"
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
  }, [open, hidden, activeFileTab, tabState.selectionVersion]);

  const showDraft = () => {
    if (onShowReviewDraft) {
      onShowReviewDraft();
      return;
    }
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
        presentation="chat"
        panelRef={setPanelEl}
        onKeyDown={handlePanelKeyDown}
        open={open}
        hidden={hidden}
        tabs={items}
        activeKey={activeKey}
        width={width}
        canvasWidth={canvasWidth}
        minMainWidth={minMainWidth}
        expanded={expanded}
        returnTo={returnTo}
        onToggleExpand={onToggleExpand}
        onResizeWidth={onWidthChange}
        newTabControl={newTabControl ?? runtime.newTabControl}
        emptyState={emptyState ?? runtime.emptyState}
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
          onCloseTab(key);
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
          {showGitInspector && (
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
                  tabIndex={-1}
                  hidden={!isTabActive}
                  aria-hidden={!isTabActive || undefined}
                  inert={!isTabActive || undefined}
                  {...(tab.kind !== "sent" &&
                    tab.kind !== "image" &&
                    tab.kind !== "pictures" &&
                    tab.kind !== "file" && {
                      role: "region",
                      "aria-label": tab.title,
                    })}
                >
                  <OutOfSight when={hidden || !isTabActive}>
                    {tab.kind === "terminal" || tab.kind === "browser" ? (
                      runtime.renderStage(tab, isTabActive)
                    ) : tab.kind === "document" ||
                      (tab.kind === "record" &&
                        tab.recordKind === "document") ? (
                      <DocumentTabStage
                        documentId={tab.id}
                        title={tab.title}
                        active={isTabActive}
                        preview={tab.preview}
                        onKeepPreview={() => store.keep(tab.key)}
                        onUnsavedChange={(next) => setTabUnsaved(tab.key, next)}
                        onTitleChange={(nextTitle) =>
                          store.update(tab.key, retitled(nextTitle))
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
                    ) : tab.kind === "new-design" ? (
                      <NewDesignStage
                        chatId={tab.chatId}
                        onTitle={(title) =>
                          store.update(tab.key, retitled(title))
                        }
                        onSaved={(id, title) => {
                          onDesignSaved?.(id);
                          store.replace(tab.key, {
                            kind: "record",
                            recordKind: "artifact",
                            id,
                            title,
                          });
                        }}
                        onDiscarded={() => store.close(tab.key)}
                      />
                    ) : tab.kind === "record" ? (
                      <BesideChatContext value={besideChat}>
                        <Suspense fallback={null}>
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
                                options?.keep ? { keep: true } : undefined,
                              )
                            }
                            onPromoteRecord={recordContext?.onPromoteRecord}
                            onUpdateTitle={(title) =>
                              store.update(tab.key, retitled(title))
                            }
                            onCloseTab={() => store.close(tab.key)}
                            version={tab.version}
                            onVersion={(version) =>
                              store.update(tab.key, pinned(version))
                            }
                            onOpenArtifact={(request) =>
                              openArtifactTab(store, request)
                            }
                          />
                        </Suspense>
                      </BesideChatContext>
                    ) : tab.kind === "pictures" ? (
                      <ChatPictureGallery
                        chatId={chat.id}
                        items={snapshot.items}
                        requested={tab.pictureId}
                        pair={tab.pair}
                        request={tab.jumpId}
                        active={isTabActive}
                        links={chat.links}
                        onLoadEarlier={
                          snapshot.earlier ? onLoadEarlier : undefined
                        }
                        loadingEarlier={loadingEarlier}
                        onShowInChat={onShowPictureStep}
                        canReview={canReview}
                        onShowDraft={showDraft}
                      />
                    ) : (
                      <ChatFileStage
                        chatId={chat.id}
                        folder={chat.folder.path}
                        harnessId={chat.harness.id}
                        tab={tab}
                        active={isTabActive}
                        working={chat.activity === "working"}
                        canReview={canReview}
                        onShowDraft={showDraft}
                        items={snapshot.items}
                      />
                    )}
                  </OutOfSight>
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
        </div>
      </TabsPanel>
    </TooltipLayer>
  );
});
