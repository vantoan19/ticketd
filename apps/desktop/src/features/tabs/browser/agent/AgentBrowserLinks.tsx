/** The ways to an agent's browser from outside its pane. */
import { IconButton } from "@/components/ui/icon-button";
import { useChatList } from "@/features/chats/chat-contexts";
import { AppWindow } from "@/lib/icons";
import type { TabTarget } from "../../owner-tabs";
import { agentBrowserTarget } from "./placement";
import { isEnded, useAgentBrowsers, useSelectedAgentBrowsers } from "./store";

/** In the list of Chats: this one has a browser open. */
export function ChatRowBrowser({ chatId }: { chatId: string }) {
  const open = useSelectedAgentBrowsers((list) =>
    // One that waits for its place, or starts, has no page yet.
    list.some((one) => one.chat === chatId && one.stage === "open"),
  );
  return (
    open && (
      <span className="inline-flex items-center gap-1">
        <AppWindow size={14} aria-hidden="true" />
        Browser
      </span>
    )
  );
}

/** Beside a step that ran `ticketd browser`: the Chat's open browser. */
export function StepBrowserLink({
  chatId,
  harness,
  onOpen,
}: {
  chatId: string;
  harness: string;
  onOpen: (target: TabTarget, opener: HTMLElement) => void;
}) {
  const open = useAgentBrowsers().filter(
    (one) => one.chat === chatId && !isEnded(one),
  );
  // A step doesn't say which agent ran it: the Chat's own comes first.
  const browser = open.find((one) => !one.agent) ?? open.at(-1);
  // For the mark of a tab that this opens again.
  const chats = useChatList("active", Boolean(browser))?.chats;
  const harnessId = chats?.find((one) => one.id === chatId)?.harness_id ?? "";
  return (
    browser && (
      <IconButton
        type="button"
        size="icon-compact"
        label="Show browser"
        onClick={(event) =>
          onOpen(
            agentBrowserTarget(browser, { id: harnessId, name: harness }),
            event.currentTarget,
          )
        }
      >
        <AppWindow aria-hidden />
      </IconButton>
    )
  );
}
