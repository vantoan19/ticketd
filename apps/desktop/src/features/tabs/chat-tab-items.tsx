import { Spinner } from "@/components/ui/spinner";
import { rememberedHarness } from "@/features/chats/harness-selection";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { useChatList } from "@/features/chats/use-chats";
import { ChatPlusRows } from "./ChatPlusRows";
import type { MainObjectOwner, OwnerTab, OwnerTabs } from "./owner-tabs";
import type { TabsPanelItem } from "./TabsPanel";

/** A board's Chat tabs: their names, marks and rows under `+`. */
export function useChatTabs(owner: MainObjectOwner, store: OwnerTabs) {
  const board = owner.kind === "board";
  const chats = useChatList("active", board)?.chats;

  function tabItem(tab: OwnerTab): Partial<TabsPanelItem> | undefined {
    if (tab.kind !== "chat") return undefined;
    const chat = chats?.find((one) => one.id === tab.chatId);
    return {
      title: chat?.title ?? tab.title,
      icon:
        chat?.activity === "working" ? (
          <Spinner size={15} aria-hidden="true" />
        ) : (
          <HarnessMark
            harness={chat?.harness_id ?? rememberedHarness() ?? "codex"}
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
