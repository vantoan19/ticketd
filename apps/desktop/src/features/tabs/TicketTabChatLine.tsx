import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { statusLabel } from "@/features/chats/model";
import { useChatFeature, useLinkedChats } from "@/features/chats/use-chats";
import { topChat } from "@/features/chats/use-ticket-chats";

/**
 * The ticket's Chat as one plain line under its properties in a Tab: the
 * Chat's title on the left, its status and an arrow on the right. It opens the
 * Chat. Nothing is drawn while the ticket has no Chat.
 */
export function TicketTabChatLine({
  ticketId,
  reference,
}: {
  ticketId: string;
  reference: string;
}) {
  const { requestChat } = useChatFeature();
  const { list } = useLinkedChats({ kind: "ticket", id: ticketId });
  const chats = (list?.chats ?? []).filter((chat) => !chat.sub_agent);
  const chat = topChat(chats) ?? chats[0];
  if (!chat) return null;
  // The line's leading icon is the Chat's own spinner while it works.
  const working =
    chat.status.rank === "working" &&
    (chat.activity === "working" || chat.activity === "waiting") &&
    ["Working", "Stopping"].includes(statusLabel(chat.status));
  return (
    <button
      type="button"
      className="ticket-tab-chat-line"
      aria-label={`Open Chat ${chat.title}, ${statusLabel(chat.status)}`}
      onClick={() =>
        requestChat({
          kind: "open",
          chatId: chat.id,
          retention: chat.retention,
          from: reference,
        })
      }
    >
      {working ? (
        <span className="contents">
          <span className="inline-flex chat-spin">
            <DesktopIcon name="LoaderCircle" size="inherit" />
          </span>
        </span>
      ) : (
        <DesktopIcon name="MessageSquare" size="inherit" />
      )}
      <span className="ticket-tab-chat-title">{chat.title}</span>
      <span className="ticket-tab-chat-status">
        <ChatStatus
          status={{
            ...chat.status,
            word: statusLabel(chat.status),
            detail: null,
          }}
          activity={chat.activity}
        />
        <DesktopIcon name="ArrowUpRight" size="inherit" />
      </span>
    </button>
  );
}
