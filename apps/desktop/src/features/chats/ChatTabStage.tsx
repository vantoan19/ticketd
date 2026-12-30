import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Spinner } from "@/components/ui/spinner";
import { useRef } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { BoardChatContext } from "@/features/chats/board-chat";
import { chatLink, openChatTab, startChatTab } from "@/features/chats/chat-tab";
import { useBoardChat } from "@/features/chats/use-board-chat";
import { ChatDetail, type ChatTabBarInfo } from "@/features/chats/ChatDetail";
import { useChatClient } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { NewChat } from "@/features/chats/NewChat";
import { NEW_CHAT } from "@/features/chats/quotes";
import { useChatRequests } from "@/features/chats/use-chats";
import { PlanNavigation } from "@/features/documents/navigation";
import { isNewChat } from "@/features/tabs/closed-chats";
import type { OwnerTab, OwnerTabs } from "@/features/tabs/owner-tabs";
import { BesideTicket, TicketNavigation } from "@/features/tickets/navigation";
import { writeClipboard } from "@/lib/clipboard";
import { shortcutLabel } from "@/lib/shortcuts";
import "@/features/chats/chat-shell.css";
import "@/features/chats/ticket-chats.css";
import "@/features/chats/chats.css";
import "@/features/tabs/record-tab.css";
import "./chat-tab.css";

const nothing = () => {};

/** The bar over a Chat in a tab: its menu and the way to the main view. */
function ChatTabBar({
  title,
  link,
  working = null,
  retention,
  onOpen,
  onClose,
}: {
  title: string;
  /** Missing until the Chat exists. */
  link?: string;
  working?: string | null;
  retention?: ChatTabBarInfo["retention"];
  onOpen: () => void;
  onClose: () => void;
}) {
  const statusLine = useStatusLine();
  const copyLink = () =>
    void writeClipboard(link!).then((failure) =>
      statusLine.show(
        failure
          ? { message: `Could not copy the link: ${failure}`, tone: "error" }
          : { message: "Copied the link" },
      ),
    );
  return (
    <div className="ui-reader-bar reader-bar" data-reader-bar="chat">
      <span className="chat-tab-id">
        <DesktopIcon name="MessageSquare" size={15} />
        Chat
      </span>
      <span className="reader-bar-spacer" aria-hidden="true" />
      {working && (
        <span className="chat-tab-busy" role="status">
          <Spinner size={14} aria-hidden="true" />
          {working}
        </span>
      )}
      {retention}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <IconButton label={`Actions for ${title}`} size="icon-compact">
            <DesktopIcon name="Ellipsis" size="inherit" />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-64" data-chat-tab-menu="">
          <DropdownMenuItem disabled={!link} onSelect={copyLink}>
            <DesktopIcon name="Link2" size={14} />
            Copy link
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={onOpen}>
            <DesktopIcon name="ArrowUpRight" size={14} />
            Open in main view
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={onClose}>
            <DesktopIcon name="X" size={14} />
            Close tab
            <DropdownMenuShortcut>
              {shortcutLabel("tabs-close")}
            </DropdownMenuShortcut>
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <Button
        type="button"
        variant="ghost"
        size="compact"
        data-chat-tab-open=""
        aria-label={`Open ${title} as main view`}
        onClick={onOpen}
      >
        <span>Open</span>
        <DesktopIcon name="ArrowUpRight" size={14} />
      </Button>
    </div>
  );
}

type ChatTab = Extract<OwnerTab, { kind: "chat" }>;

/**
 * A Chat beside a board: the Chats screen's own views under the tab's bar. Only
 * the tab on screen is mounted; its unsent message is kept by Chat.
 */
export function ChatTabStage({
  tab,
  store,
  boardName,
  boardId,
}: {
  /** The board the Tabs belong to. */
  boardId?: string;
  tab: ChatTab;
  store: OwnerTabs;
  /** Where the Chat sits, for the way back out of its own views. */
  boardName: string;
}) {
  const client = useChatClient();
  const { requestChat } = useChatRequests();
  const close = () => store.close(tab.key);
  const fresh = isNewChat(tab.chatId);
  const stage = useRef<HTMLDivElement>(null);
  const board = useBoardChat(boardId, tab.chatId, stage);
  const openNew = () => {
    // A New Chat's words go with it, unless the Chats screen holds its own.
    const from = draftOf(client, tab.chatId).snapshot();
    const main = draftOf(client, NEW_CHAT);
    if (from.text && main.canPrefill())
      main.setText(from.text, from.tokens, true);
    requestChat({ kind: "new" });
  };

  return (
    <BesideTicket.Provider value={boardName}>
      <TicketNavigation.Provider
        value={(reference) => {
          store.open({
            kind: "record",
            recordKind: "ticket",
            id: reference,
            reference,
            title: reference,
          });
        }}
      >
        <PlanNavigation.Provider
          value={(id) => {
            store.open({
              kind: "record",
              recordKind: "plan",
              id,
              title: "Plan",
            });
          }}
        >
          <BoardChatContext.Provider value={board}>
            <div
              ref={stage}
              className="record-tab-stage chat-tab-stage"
              data-board-chat={board && !fresh ? tab.chatId : undefined}
            >
              {fresh ? (
                <>
                  <ChatTabBar
                    title={tab.title}
                    onOpen={openNew}
                    onClose={close}
                  />
                  <div className="chat-layout">
                    <NewChat
                      inTab
                      draftId={tab.chatId}
                      expanded={false}
                      single
                      onExpand={nothing}
                      onReturn={nothing}
                      onClose={close}
                      onCreated={(chatId) =>
                        store.replace(tab.key, {
                          kind: "chat",
                          chatId,
                          title: tab.title,
                        })
                      }
                    />
                  </div>
                </>
              ) : (
                <ChatDetail
                  key={tab.chatId}
                  id={tab.chatId}
                  title={tab.title}
                  expanded={false}
                  single
                  returnLabel={boardName}
                  onExpand={nothing}
                  onReturn={nothing}
                  onClose={close}
                  onNewChat={() => startChatTab(client, store)}
                  onBranched={(chatId) => openChatTab(store, chatId, "Chat")}
                  tabBar={({ chat, working, retention }) => (
                    <ChatTabBar
                      title={chat?.title ?? tab.title}
                      link={chatLink(tab.chatId, chat?.title ?? tab.title)}
                      working={working}
                      retention={retention}
                      onOpen={() =>
                        requestChat({
                          kind: "open",
                          chatId: tab.chatId,
                          retention: chat?.retention ?? "active",
                        })
                      }
                      onClose={close}
                    />
                  )}
                />
              )}
            </div>
          </BoardChatContext.Provider>
        </PlanNavigation.Provider>
      </TicketNavigation.Provider>
    </BesideTicket.Provider>
  );
}
