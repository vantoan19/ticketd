import {
  ArrowUpRight,
  Bot,
  LoaderCircle,
  MessageSquare,
  Plus,
} from "lucide-react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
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
import { StatusLabel } from "@/components/ui/status-label";
import { WaitingGate } from "@/components/ui/waiting";
import { useWaitingDelay } from "@/lib/waiting";
import { RailSection } from "@/features/tickets/RailSection";
import { ChatStatus } from "@/features/chats/ChatStatus";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { ChatSummary } from "@/features/chats/client";
import {
  chatCount,
  emphasised,
  needsYou,
  statusLabel,
} from "@/features/chats/model";
import { useChatFeature, useLinkedChats } from "@/features/chats/use-chats";
import {
  topChat,
  useChatAboutTicket,
  type ChatTicket,
} from "@/features/chats/use-ticket-chats";

function subAgentEntryStatus(chat: ChatSummary) {
  const running = chat.sub_agent?.status === "running";
  const needs = needsYou(chat.status);
  return {
    label: statusLabel(chat.status),
    needsYou: needs,
    spinning: running && !needs,
    attention: running || needs,
    failed: chat.sub_agent?.status === "failed",
  };
}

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
  hideEmpty = false,
  linked,
}: {
  ticket: ChatTicket;
  /** The ticket's Project's folder, offered to a new Chat. */
  folder: string | null;
  chip?: boolean;
  hideEmpty?: boolean;
  /** Optional shared `useLinkedChats` result from a parent that already tracks failures. */
  linked?: ReturnType<typeof useLinkedChats>;
}) {
  const { requestChat } = useChatFeature();
  const own = useLinkedChats(linked ? null : { kind: "ticket", id: ticket.id });
  const { list, retry } = linked ?? own;
  const waitingChats = useWaitingDelay(!list, ticket.id);
  const chatAbout = useChatAboutTicket(ticket, folder);
  const chats = list?.chats ?? [];
  if (hideEmpty && (!list || (!list.error && chats.length === 0))) return null;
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
          <MessageSquare aria-hidden />
          Chat about this ticket
        </ContextMenuItem>
      )}
    </>
  );
  const menu = chats.length > 0 && (
    <ContextMenuTarget label="Chats actions" ring="chip" menu={rows}>
      <span className="inline-flex min-w-0">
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
              <DesktopIcon name="ChevronRight" size={12} />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" collisionPadding={8}>
            {chats.map((chat) => {
              const sub = chat.sub_agent;
              if (sub) {
                const info = subAgentEntryStatus(chat);
                return (
                  <DropdownMenuItem
                    key={`${chat.id}:${sub.id}`}
                    aria-label={`${sub.title}, Sub-agent in ${chat.title}, ${info.label}`}
                    onSelect={() =>
                      requestChat({
                        kind: "open",
                        chatId: chat.id,
                        retention: chat.retention,
                        from: ticket.reference,
                        subAgent: sub.id,
                      })
                    }
                  >
                    <Bot className="linked-chats-mark" aria-hidden />
                    <span
                      className="linked-chats-item linked-chats-subagent-item"
                      data-attention={info.attention ? "" : undefined}
                    >
                      <span className="linked-chats-item-main">
                        <span className="linked-chats-item-title">
                          {sub.title}
                        </span>
                        <span className="linked-chats-item-sub">
                          in {chat.title}
                        </span>
                      </span>
                      <span
                        className="linked-chats-subagent-status"
                        data-attention={info.attention ? "" : undefined}
                        data-failed={info.failed ? "" : undefined}
                      >
                        {info.needsYou ? (
                          <StatusLabel tone="attention" size="caption">
                            {info.label}
                          </StatusLabel>
                        ) : (
                          <>
                            {info.spinning && (
                              <LoaderCircle
                                size={12}
                                className="chat-spin"
                                aria-hidden="true"
                              />
                            )}
                            <span>{info.label}</span>
                          </>
                        )}
                      </span>
                    </span>
                  </DropdownMenuItem>
                );
              }
              return (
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
                    <span className="linked-chats-item-title">
                      {chat.title}
                    </span>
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
              );
            })}
            {chatAbout && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={chatAbout}>
                  <MessageSquare aria-hidden />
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
    waitingChats ? (
      <WaitingGate when={waitingChats}>
        <span className="linked-chats-note" role="status">
          Loading Chats…
        </span>
      </WaitingGate>
    ) : null
  ) : list.error ? (
    <FailureState size="inline" failure={list.error} onRetry={retry} />
  ) : null;
  const showStandaloneAction = hideEmpty && list?.error ? null : action;
  // A ticket in Trash with no Chats has nothing to show: no orphan label.
  if (!state && !menu && !showStandaloneAction) return null;
  if (chip)
    return (
      <>
        {menu || state}
        {!menu && showStandaloneAction}
      </>
    );
  return (
    <RailSection label="Chats">
      <div className="linked-chats">
        {state}
        {menu}
        {showStandaloneAction}
      </div>
    </RailSection>
  );
}
