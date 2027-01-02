import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import { useTabHarness } from "@/features/chats/harness-selection";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatList } from "@/features/chats/chat-contexts";
import { ChatPlusRows } from "./ChatPlusRows";
import type { MainObjectOwner, OwnerTab, OwnerTabs } from "./owner-tabs";
import type { TabsPanelItem } from "./TabsPanel";

/** A board's Chat tabs: their names, marks and rows under `+`. */
export function useChatTabs(owner: MainObjectOwner, store: OwnerTabs) {
  const board = owner.kind === "board";
  const chats = useChatList("active", board)?.chats;
  const newChatHarness = useTabHarness();

  function tabItem(tab: OwnerTab): Partial<TabsPanelItem> | undefined {
    if (tab.kind !== "chat") return undefined;
    const chat = chats?.find((one) => one.id === tab.chatId);
    const harness = chat?.harness_id ?? newChatHarness;
    const title = chat?.title ?? tab.title;
    const name = chat?.started_agent_name
      ? `${title} · ${chat.started_agent_name}`
      : undefined;
    return {
      title,
      ...(name && { tooltip: name, tooltipAlways: true, listName: name }),
      icon:
        chat?.activity === "working" ? (
          <Spinner size={15} aria-hidden="true" />
        ) : !harness ? (
          <DesktopIcon name="MessageSquare" size={15} />
        ) : (
          <HarnessMark
            harness={harness}
            name={chat?.harness_name ?? "Harness"}
            decorative
          />
        ),
      ...(chat?.needs_you && { mark: "asks" as const }),
    };
  }

  return {
    tabItem,
    plusRows: board ? (
      <ChatPlusRows boardId={owner.id} store={store} chats={chats} />
    ) : undefined,
  };
}
