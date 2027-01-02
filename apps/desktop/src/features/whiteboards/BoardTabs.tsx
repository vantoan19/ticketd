import { useStatusLine } from "@/components/ui/use-status-line";
import {
  useMemo,
  useSyncExternalStore,
  type ComponentProps,
  type RefObject,
} from "react";
import { useSteady } from "@/lib/steady";
import { openChatTab, startChatTab } from "@/features/chats/chat-tab";
import { useChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { openDocumentInMainObjectTab } from "@/features/tabs/document-tab-opener";
import { useChatList } from "@/features/chats/use-chats";
import { MainObjectTabsPanel } from "@/features/tabs/MainObjectTabsPanel";
import { MainObjectHeaderControls } from "@/features/tabs/MainObjectWorkspace";
import {
  useMainObjectPanelState,
  useMainObjectTabs,
} from "@/features/tabs/main-object-tabs-context";
import { clampTabsPanelWidth } from "@/features/tabs/tabs-storage";
import { useRecordTabsLayout } from "@/features/tabs/use-record-tabs-layout";
import "./board-tabs.css";

const NONE_GOING: string[] = [];
const unchanging = () => () => {};

/**
 * The Tabs beside an open board, which hold its Chats. Each board keeps its own
 * tabs and whether they show.
 */
export function useBoardTabs({
  boardId,
  name,
  active,
  width,
  mainRef,
}: {
  boardId: string;
  name: string | undefined;
  /** Whether the board is open and on screen. */
  active: boolean;
  /** The whole pane's width: the board's and the Tabs'. */
  width: number;
  mainRef: RefObject<HTMLElement | null>;
}) {
  const client = useChatClient();
  const tabs = useMainObjectTabs();
  const shared = useMainObjectPanelState(tabs);
  const store = useMemo(
    () => tabs.registry.forOwner({ kind: "board", id: boardId }),
    [tabs.registry, boardId],
  );
  const snapshot = useSyncExternalStore(store.subscribe, store.snapshot);
  const panelWidth = clampTabsPanelWidth(shared.width, width);
  const layout = useRecordTabsLayout({
    store: active ? store : null,
    open: active && snapshot.panelOpen,
    canvasWidth: width,
    panelWidth,
    mainRef,
    setPanelOpen: store.setPanelOpen,
    preserveOpenerOnReopen: true,
  });
  const hasChats = snapshot.open.some((tab) => tab.kind === "chat");
  const chats = useChatList("active", hasChats)?.chats;
  const owner = {
    kind: "board" as const,
    id: boardId,
    ...(name && { label: name }),
  };
  // A Chat at work, or a running Terminal, out of sight.
  const busy =
    !layout.open &&
    (Boolean(tabs.extensions.hasRunningTerminal?.(owner)) ||
      snapshot.open.some(
        (tab) =>
          tab.kind === "chat" &&
          chats?.some(
            (chat) => chat.id === tab.chatId && chat.activity === "working",
          ),
      ));

  const controls: ComponentProps<typeof MainObjectHeaderControls> = {
    tabsOpen: layout.open,
    tabsRunningTerminal: busy,
    onToggleTabs: layout.togglePanel,
  };
  const chatTabs = snapshot.open.filter((tab) => tab.kind === "chat");
  // The Chat on screen beside the board, or the one opened last.
  const current =
    chatTabs.find((tab) => tab.key === snapshot.active) ?? chatTabs.at(-1);
  const draft = current ? draftOf(client, current.chatId) : null;
  const going = useSyncExternalStore(
    draft?.subscribe ?? unchanging,
    () => draft?.snapshot().notes ?? NONE_GOING,
  );
  /** Opens a Chat beside the board and puts the caret in its message box. */
  const openChat = useSteady((chatId: string, title: string) => {
    openChatTab(store, chatId, title);
    layout.openPanel();
  });
  const openAttachment = useSteady((uri: string, label: string | undefined) => {
    const fallback = uri.split("/").filter(Boolean).pop() ?? "File";
    store.open({
      kind: "attachment",
      title: label?.trim() || fallback,
      target: { uri },
    });
    layout.openPanel();
  });
  /** A ticket or Document, in the Tabs' preview slot. */
  const openRecord = useSteady(
    (record: {
      kind: "ticket" | "document";
      record_id: string;
      label: string;
      title: string;
    }) => {
      if (record.kind === "document")
        openDocumentInMainObjectTab(store, record.record_id, {
          title: record.title,
        });
      else
        store.open({
          kind: "record",
          recordKind: "ticket",
          id: record.label,
          reference: record.label,
          // As every ticket tab: named by its reference.
          title: record.label,
        });
      layout.openPanel();
    },
  );
  const statusLine = useStatusLine();
  const share = (ids: readonly string[]) => {
    let chatId = current?.chatId;
    if (current) openChat(current.chatId, current.title);
    else {
      // Only the New Chat actions bring a closed draft back.
      const key = startChatTab(client, store, { empty: true });
      layout.openPanel();
      const started = store.snapshot().open.find((tab) => tab.key === key);
      chatId = started?.kind === "chat" ? started.chatId : undefined;
    }
    if (chatId && !draftOf(client, chatId).addNotes([...ids]))
      statusLine.show({
        message:
          "Couldn’t add the notes: a message is being sent. Add them once it has gone.",
        tone: "error",
      });
    setTimeout(() =>
      document
        .querySelector<HTMLTextAreaElement>(
          "[data-tabs-panel] .chat-composer textarea",
        )
        ?.focus({ preventScroll: true }),
    );
  };

  return {
    going,
    share,
    openChat,
    expanded: layout.expanded,
    rememberFocus: layout.rememberFocus,
    controls,
    openRecord,
    openAttachment,
    startChat: () => {
      startChatTab(client, store);
      layout.openPanel();
    },
    panel: active && (
      <MainObjectTabsPanel
        owner={owner}
        store={store}
        open={layout.open}
        width={panelWidth}
        canvasWidth={width}
        expanded={layout.expanded}
        returnTo={layout.singlePane ? (name ?? "Board") : undefined}
        onWidthChange={tabs.registry.setPanelWidth}
        onToggleExpand={layout.toggle}
        onRestoreExpanded={layout.restore}
        onOpenPanel={layout.openPanel}
      />
    ),
  };
}
