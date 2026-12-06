import { ArrowUpRight, ChevronRight, Plus } from "lucide-react";
import { ContextMenuItem } from "@/components/ui/context-menu";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { Button } from "@/components/ui/button";
import { FailureState } from "@/components/ui/failure-alert";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { RailSection } from "@/features/tickets/RailSection";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { chatCount, emphasised, statusLabel } from "@/features/chats/model";
import { useChatFeature, useLinkedChats } from "@/features/chats/use-chats";
import {
  topChat,
  useChatAboutTicket,
  type ChatTicket,
} from "@/features/chats/use-ticket-chats";

/**
 * The ticket's Chats as one quiet line, `3 Chats · ● Approval needed ›`, that
 * opens a menu of them, with Chat about this ticket under it. The menu is a
 * snapshot; the line itself follows every Chat's status as it changes. In the
 * narrow chip bar the line is a chip.
 */
export function LinkedChats({
  ticket,
  folder,
  chip = false,
}: {
  ticket: ChatTicket;
  /** The ticket's Project's folder, offered to a new Chat. */
  folder: string | null;
  chip?: boolean;
}) {
  const { requestChat } = useChatFeature();
  const { list, retry } = useLinkedChats({ kind: "ticket", id: ticket.id });
  const chatAbout = useChatAboutTicket(ticket, folder);
  const chats = list?.chats ?? [];
  const top = topChat(chats);
  const action = chatAbout && (
    <Button variant="ghost" size="sm" onClick={chatAbout}>
      <Plus aria-hidden />
      Chat about this ticket
    </Button>
  );
  const rows = () => (
    <>
      {top && (
        <ContextMenuItem
          onSelect={() =>
            requestChat({
              kind: "open",
              chatId: top.id,
              retention: top.retention,
              from: ticket.reference,
            })
          }
        >
          <ArrowUpRight aria-hidden />
          Open {chats.length > 1 ? "latest " : ""}Chat
        </ContextMenuItem>
      )}
      {chatAbout && (
        <ContextMenuItem onSelect={chatAbout}>
          <Plus aria-hidden />
          Chat about this ticket
        </ContextMenuItem>
      )}
    </>
  );
  const menu = chats.length > 0 && (
    <ContextMenuTarget label="Chats actions" ring="chip" menu={rows}>
      <span className="contents">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="ghost"
              size="sm"
              aria-label={`Chats: ${chats.length}${top ? `, ${statusLabel(top.status)}` : ""}`}
            >
              <span className="linked-chats-line">
                <span>{chatCount(chats.length)}</span>
                {top && (
                  <>
                    <span aria-hidden="true">·</span>
                    <ChatStatus
                      status={{
                        ...top.status,
                        word: statusLabel(top.status),
                        detail: null,
                      }}
                      activity={top.activity}
                    />
                  </>
                )}
              </span>
              <ChevronRight aria-hidden />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" collisionPadding={8}>
            {chats.map((chat) => (
              <DropdownMenuItem
                key={chat.id}
                aria-label={`${chat.title}, ${chat.harness_name}, ${statusLabel(chat.status)}`}
                onSelect={() =>
                  requestChat({
                    kind: "open",
                    chatId: chat.id,
                    retention: chat.retention,
                    from: ticket.reference,
                  })
                }
              >
                <HarnessMark
                  harness={chat.harness_id}
                  name={chat.harness_name}
                  className="linked-chats-mark"
                  decorative
                />
                <span
                  className="linked-chats-item"
                  data-attention={emphasised(chat.status) ? "" : undefined}
                >
                  <span className="linked-chats-item-title">{chat.title}</span>
                  <ChatStatus
                    status={{
                      ...chat.status,
                      word: statusLabel(chat.status),
                      detail: null,
                    }}
                    activity={chat.activity}
                  />
                </span>
              </DropdownMenuItem>
            ))}
            {chatAbout && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={chatAbout}>
                  <Plus aria-hidden />
                  Chat about this ticket
                </DropdownMenuItem>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
      </span>
    </ContextMenuTarget>
  );
  const state = !list ? (
    <span className="linked-chats-note" role="status">
      Loading Chats…
    </span>
  ) : list.error ? (
    <FailureState size="inline" failure={list.error} onRetry={retry} />
  ) : null;
  // A ticket in Trash with no Chats has nothing to show: no orphan label.
  if (!state && !menu && !action) return null;
  if (chip)
    return (
      <>
        {menu || state}
        {!menu && action}
      </>
    );
  return (
    <RailSection label="Chats">
      <div className="linked-chats">
        {state}
        {menu}
        {action}
      </div>
    </RailSection>
  );
}
