/** The way between a Chat and the one that continues it, drawn as a discussion's crumb is. */
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/ui/tooltip";
import type { FollowedChat } from "@/features/chats/recipient";
import { useChatFeature } from "@/features/chats/use-chats";
import { ArrowLeft, ArrowRight } from "@/lib/icons";

export function ContinuedLink({
  chat,
  back = false,
}: {
  chat: FollowedChat;
  /** Leads to the Chat this one continues; otherwise to one that continues it. */
  back?: boolean;
}) {
  const { requestChat } = useChatFeature();
  const words = back
    ? `Continues ${chat.title}`
    : `Continued with ${chat.agent_name}`;
  return (
    <Button
      type="button"
      variant="ghost"
      size="xs"
      onClick={() =>
        requestChat({
          kind: "open",
          chatId: chat.chat_id,
          retention: "active",
        })
      }
    >
      {back && <ArrowLeft aria-hidden />}
      <Tooltip content={words} overflowOnly>
        <span className="truncate">{words}</span>
      </Tooltip>
      {back ? <span aria-hidden="true">/</span> : <ArrowRight aria-hidden />}
    </Button>
  );
}
