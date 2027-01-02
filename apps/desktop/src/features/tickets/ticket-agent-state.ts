import { useEffect, useEffectEvent, useRef, useState } from "react";
import type { ChatSummary } from "@/features/chats/client";
import type { TicketAgent } from "@/features/chats/ticket-agents";
import type { ChatRequest } from "@/features/chats/ticket-chat";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { matchesShortcut } from "@/lib/shortcuts";

type ChatTarget = {
  chatId: string;
  retention: ChatSummary["retention"];
  subAgent?: string;
  requestId?: string;
};

export type TicketAgentState =
  | {
      kind: "request";
      request: "approval" | "question";
      target: ChatTarget;
      agent?: TicketAgent;
      chat?: ChatSummary;
    }
  | { kind: "interrupted"; agents: TicketAgent[] }
  | { kind: "stopped"; chat: ChatSummary }
  | { kind: "silent"; chat: ChatSummary; minutes: number }
  | {
      kind: "working";
      agents: TicketAgent[];
      chat?: ChatSummary;
      interrupted?: TicketAgent[];
    };

export function agentCardName(state: TicketAgentState) {
  if (state.kind === "request") return "Request from an agent";
  if (state.kind === "interrupted") return "Interrupted";
  if (state.kind === "working" && state.agents.some((agent) => agent.work))
    return "Working";
  return "Agents on this ticket";
}

export function showsTrackedWork(state: TicketAgentState | null) {
  return (
    state?.kind === "interrupted" ||
    (state?.kind === "working" && state.agents.some((agent) => agent.work)) ||
    (state?.kind === "request" &&
      Boolean(state.agent?.work || state.agent?.request_after_finish))
  );
}

export function agentTarget(
  agent: TicketAgent,
  requestId?: string,
): ChatTarget {
  return {
    chatId: agent.chat_id,
    retention: agent.retention,
    ...(agent.sub_agent && { subAgent: agent.sub_agent }),
    ...(requestId && { requestId }),
  };
}

export function openAgentChat(
  { chatId, retention, subAgent, requestId }: ChatTarget,
  reference: string,
  view = false,
): Extract<ChatRequest, { kind: "open" }> {
  return {
    kind: "open",
    chatId,
    retention,
    from: reference,
    ...(view && subAgent && { subAgent }),
    ...(requestId && { requestId }),
  };
}

export function chatTarget(state: TicketAgentState): ChatTarget | undefined {
  if (state.kind === "request") return state.target;
  if (state.kind === "interrupted") {
    const first = state.agents[0];
    return first && agentTarget(first);
  }
  if (state.kind === "working") {
    const first = state.agents.find((agent) => agent.work) ?? state.agents[0];
    if (first) return agentTarget(first);
  }
  const chat = state.chat;
  return chat && { chatId: chat.id, retention: chat.retention };
}

/** True only when every agent/Chat represented by `state` belongs to `chatId`. */
export function isSolelyInspectingChat(
  state: TicketAgentState,
  chatId: string | null,
): boolean {
  if (!chatId) return false;
  switch (state.kind) {
    case "request":
      return (
        state.target.chatId === chatId &&
        (!state.agent || state.agent.chat_id === chatId) &&
        (!state.chat || state.chat.id === chatId)
      );
    case "stopped":
    case "silent":
      return state.chat.id === chatId;
    case "interrupted":
      return (
        state.agents.length > 0 &&
        state.agents.every((agent) => agent.chat_id === chatId)
      );
    case "working": {
      const allAgents = [...state.agents, ...(state.interrupted ?? [])];
      if (allAgents.length > 0) {
        return (
          allAgents.every((agent) => agent.chat_id === chatId) &&
          (!state.chat || state.chat.id === chatId)
        );
      }
      return state.chat?.id === chatId;
    }
  }
}

/** O is scoped to the open Ticket, including its compact header. */
export function useOpenTicketAgentChat(
  state: TicketAgentState | null,
  reference: string,
  active = true,
  /** The Chat of a ticket's step, which opens with the ticket beside it. */
  step?: ChatTarget,
) {
  const origin = useRef<HTMLElement>(null);
  const { requestChat } = useChatRequests();
  const target = step ?? (state && chatTarget(state));
  const openChat = () => {
    if (step)
      requestChat({ ...openAgentChat(step, reference, true), beside: true });
    else if (target)
      requestChat(
        openAgentChat(
          target,
          reference,
          state?.kind === "request" ||
            state?.kind === "interrupted" ||
            (state?.kind === "working" &&
              (state.agents.some((agent) => agent.work) ||
                Boolean(target.subAgent))),
        ),
      );
  };
  const openOnKey = useEffectEvent((event: KeyboardEvent) => {
    const target = event.target;
    const pane = origin.current?.closest(".ticket-detail, .detail-content");
    if (
      !event.defaultPrevented &&
      !event.isComposing &&
      !event.repeat &&
      matchesShortcut(event, "ticket-agent-chat") &&
      target instanceof Element &&
      pane?.contains(target) &&
      !origin.current?.closest("[hidden], [inert]") &&
      !target.closest(
        "input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=textbox]",
      ) &&
      !document.querySelector(
        "[role=dialog], [role=alertdialog], [role=menu], [role=listbox], [data-slot=popover-content]",
      )
    ) {
      event.preventDefault();
      openChat();
    }
  });
  const chatId = target?.chatId;
  useEffect(() => {
    if (!active || !chatId) return;
    const press = (event: KeyboardEvent) => openOnKey(event);
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  }, [active, chatId]);
  return {
    openChat,
    setOrigin: (element: HTMLElement | null) => {
      origin.current = element;
    },
  };
}

function turnIsWorking(chat: ChatSummary) {
  return chat.status.rank === "working" && chat.turn_running !== false;
}

/** Compatibility for links still described by a Chat summary. */
export function linkedTicketSignal(chat: ChatSummary | undefined) {
  if (!chat) return null;
  const pending =
    chat.legacy_ticket_request === undefined && !chat.tracked_main_turn
      ? chat.status.rank
      : chat.legacy_ticket_request;
  if (pending === "approval" || pending === "question") return pending;
  return !chat.tracked_main_turn && turnIsWorking(chat) ? "working" : null;
}

const minute = 60_000;
const silence = 10 * minute;

/** Wake at the first silence threshold, then at the next elapsed minute. */
export function useAgentActivityTime(chats: ChatSummary[]) {
  const [now, setNow] = useState(Date.now);
  let next = Infinity;
  for (const chat of chats) {
    if (!turnIsWorking(chat)) continue;
    const last = Date.parse(chat.updated_at);
    if (!Number.isFinite(last)) continue;
    const wake = Math.max(
      last + silence,
      last + (Math.floor((now - last) / minute) + 1) * minute,
    );
    next = Math.min(next, wake);
  }
  useEffect(() => {
    if (!Number.isFinite(next)) return;
    const timer = window.setTimeout(
      () => setNow(Date.now()),
      Math.max(0, next - Date.now()),
    );
    return () => window.clearTimeout(timer);
  }, [next, now]);
  return now;
}

/** Only the first state applies. Approvals projected for credited agents also
 * include agents whose Chats have no direct link to the ticket. */
export function agentState(
  chats: ChatSummary[],
  agents: TicketAgent[],
  now: number,
): TicketAgentState | null {
  const asking = agents.find((agent) => agent.approval);
  if (asking)
    return {
      kind: "request",
      request: "approval",
      target: agentTarget(asking, asking.approval?.id),
      agent: asking,
    };
  const legacyChats = chats.filter((chat) => !chat.tracked_main_turn);
  const legacyRequest = (chat: ChatSummary) =>
    chat.legacy_ticket_request === undefined
      ? chat.tracked_main_turn
        ? null
        : chat.status.rank
      : chat.legacy_ticket_request;
  const approval = chats.find((chat) => legacyRequest(chat) === "approval");
  const askingQuestion = agents.find((agent) => agent.question);
  if (!approval && askingQuestion)
    return {
      kind: "request",
      request: "question",
      target: agentTarget(askingQuestion, askingQuestion.question?.id),
      agent: askingQuestion,
    };
  const request =
    approval ?? chats.find((chat) => legacyRequest(chat) === "question");
  if (request)
    return {
      kind: "request",
      request: approval ? "approval" : "question",
      target: { chatId: request.id, retention: request.retention },
      chat: request,
    };
  const running = agents.filter((agent) => agent.work?.state !== "interrupted");
  const interrupted = agents.filter(
    (agent) => agent.work?.state === "interrupted",
  );
  if (running.some((agent) => agent.work))
    return { kind: "working", agents: running, interrupted };
  if (interrupted.length)
    return { kind: "interrupted", agents: [...interrupted, ...running] };
  const stopped = legacyChats.find(
    (chat) => chat.interruption === "stopped" || chat.interruption === "quit",
  );
  if (stopped) return { kind: "stopped", chat: stopped };
  const silent = legacyChats.find(
    (chat) =>
      turnIsWorking(chat) && now - Date.parse(chat.updated_at) >= silence,
  );
  if (silent)
    return {
      kind: "silent",
      chat: silent,
      minutes: Math.floor((now - Date.parse(silent.updated_at)) / minute),
    };
  const working = legacyChats.find((chat) => chat.status.rank === "working");
  return running.length || working
    ? { kind: "working", agents: running, ...(working && { chat: working }) }
    : null;
}
