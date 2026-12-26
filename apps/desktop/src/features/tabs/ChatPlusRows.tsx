import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenuItem,
  DropdownMenuSeparator,
} from "@/components/ui/dropdown-menu";
import { openChatTab, startChatTab } from "@/features/chats/chat-tab";
import { useChatClient, type ChatSummary } from "@/features/chats/client";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { compactAgo } from "@/lib/format";
import { closedChats } from "./closed-chats";
import type { OwnerTabs } from "./owner-tabs";

/** How many closed Chats `+` offers to bring back. */
const OFFERED = 5;

/** The rows over Terminal under `+`, read as the menu opens. */
export function ChatPlusRows({
  boardId,
  store,
  chats,
}: {
  boardId: string;
  store: OwnerTabs;
  chats: readonly ChatSummary[] | undefined;
}) {
  const client = useChatClient();
  const open = new Set(
    store
      .snapshot()
      .open.map((tab) => (tab.kind === "chat" ? tab.chatId : null)),
  );
  const closed = new Set(closedChats(boardId));
  return (
    <>
      <DropdownMenuItem onSelect={() => startChatTab(client, store)}>
        <DesktopIcon name="MessageSquarePlus" size="inherit" />
        <span>New Chat</span>
      </DropdownMenuItem>
      {chats
        ?.filter((chat) => closed.has(chat.id) && !open.has(chat.id))
        .slice(0, OFFERED)
        .map((chat) => (
          <DropdownMenuItem
            key={chat.id}
            onSelect={() => openChatTab(store, chat.id, chat.title)}
          >
            <HarnessMark
              harness={chat.harness_id}
              name={chat.harness_name}
              decorative
              // As the menu's other icons: 14px, in its text color.
              className="!w-3.5 [&>svg]:!text-foreground"
            />
            <span className="min-w-0 flex-1 truncate">{chat.title}</span>
            <span className="text-muted-foreground tabular-nums">
              {compactAgo(chat.updated_at)}
            </span>
          </DropdownMenuItem>
        ))}
      <DropdownMenuSeparator />
    </>
  );
}
