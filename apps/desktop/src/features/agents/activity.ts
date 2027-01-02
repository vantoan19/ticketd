/**
 * What each saved Agent is doing now, worked out from the Chats this computer keeps
 * and the questions asked from discussions. The directory, the Overview, Requests and
 * the sidebar all read it.
 */
import type { Agent, AgentChats } from "@/features/agents/client";
import type { ChatSummary } from "@/features/chats/client";
import type { AgentWork } from "@/lib/api/agent-work";
import { dayLabel, listTime } from "@/lib/format";

export type ItemGroup = "needs" | "working" | "waiting" | "recent";

/** One Chat of one Agent, as a row in any of the Agent lists. */
export type AgentItem = {
  agentId: string;
  chatId: string;
  /** The Chat's title, or the record a discussion question is about. */
  title: string;
  group: ItemGroup;
  /** The short word for where it stands, such as "Approval needed". */
  state: string;
  /** The waiting question, the step being worked on, or how it ended. */
  detail: string | null;
  /** Since when it has stood like this, or when it was last written to. */
  at: string;
  unseen: boolean;
  /** Set for a question asked from a discussion. */
  work: AgentWork | null;
  /** The Chat is on another Agent's question, so what it shows is not this one's. */
  shared?: boolean;
};

export type AgentNow =
  | { kind: "needs"; item: AgentItem }
  | { kind: "working"; item: AgentItem; waiting: number }
  | { kind: "unavailable"; why: string }
  | { kind: "available"; lastUsed: string | null };

export type AgentActivity = {
  now: AgentNow;
  /** Every Chat and question of the Agent, newest first. */
  items: AgentItem[];
};

export type ActivityInput = {
  agents: readonly Agent[];
  agentChats: readonly AgentChats[];
  chats: readonly ChatSummary[];
  /** Newest first. */
  work: readonly AgentWork[];
  /** Why each Chat app cannot start work, by id. A ready one is not listed. */
  unavailable: ReadonlyMap<string, string>;
};

export function agentActivity({
  agents,
  agentChats,
  chats,
  work,
  unavailable,
}: ActivityInput): ReadonlyMap<string, AgentActivity> {
  const byId = new Map(chats.map((chat) => [chat.id, chat]));
  return new Map(
    agents.map((agent) => {
      const asked = work.filter((item) => item.request.agent_id === agent.id);
      const own = new Set(
        agentChats
          .filter((entry) => entry.agent_id === agent.id)
          .flatMap((entry) => entry.chat_ids),
      );
      const items: AgentItem[] = [];
      for (const chatId of own) {
        const chat = byId.get(chatId);
        if (!chat) continue;
        const question = asked.find(
          (item) =>
            item.request.chat_id === chatId && item.request.state !== "waiting",
        );
        // A shared Chat is on its latest question; its state is that Agent's.
        const owner = work.find(
          (item) =>
            item.request.chat_id === chatId && item.request.state !== "waiting",
        );
        if (!owner || owner.request.agent_id === agent.id)
          items.push(chatItem(agent.id, chat, question ?? null));
        else if (question) items.push(passedItem(agent.id, chatId, question));
        else if (!asked.some((item) => item.request.chat_id === chatId))
          items.push(chatItem(agent.id, chat, null));
      }
      // A queued question stands on its own: its Chat is busy with another.
      for (const item of asked)
        if (item.request.state === "waiting")
          items.push(queuedItem(agent.id, item));
      items.sort((left, right) => right.at.localeCompare(left.at));
      return [
        agent.id,
        { items, now: now(agent, items, asked, unavailable) },
      ] as const;
    }),
  );
}

function now(
  agent: Agent,
  items: readonly AgentItem[],
  asked: readonly AgentWork[],
  unavailable: ReadonlyMap<string, string>,
): AgentNow {
  const needs = items.find((item) => item.group === "needs");
  if (needs) return { kind: "needs", item: needs };
  const working = items.find((item) => item.group === "working");
  if (working)
    return {
      kind: "working",
      item: working,
      waiting: items.filter((item) => item.group === "waiting").length,
    };
  const why = unavailable.get(agent.runs_with.harness);
  if (why) return { kind: "unavailable", why };
  const used = [
    ...items.map((item) => item.at),
    ...asked.map((a) => a.asked_at),
  ]
    .sort()
    .at(-1);
  return { kind: "available", lastUsed: used ?? null };
}

function chatItem(
  agentId: string,
  chat: ChatSummary,
  work: AgentWork | null,
): AgentItem {
  const { status } = chat;
  const base = {
    agentId,
    chatId: chat.id,
    title: work?.title ?? chat.title,
    at: chat.updated_at,
    unseen: status.unseen,
    work,
  };
  const step = chat.current_step ?? work?.question ?? status.detail ?? null;
  if (chat.needs_you)
    return {
      ...base,
      group: "needs",
      state: status.word,
      detail: status.detail ?? null,
    };
  if (status.rank === "working" || status.rank === "monitoring")
    return { ...base, group: "working", state: status.word, detail: step };
  // How a discussion question ended when its Chat says nothing more about it.
  const left = work && leftWith(work);
  if (left)
    return { ...base, group: "needs", state: left, detail: work.question };
  return {
    ...base,
    group: "recent",
    state: status.unseen
      ? "New reply"
      : work?.request.state === "answered"
        ? "Replied"
        : (status.label ?? status.word),
    detail: status.detail ?? chat.preview ?? null,
  };
}

/** What still waits on the person after a question stopped short of an answer. */
function leftWith({ request }: AgentWork) {
  if (request.resumable) return "Interrupted";
  if (request.state === "unconfirmed") return "Delivery unknown";
  if (request.state === "unanswered") return "No reply";
  return null;
}

/** A question in a Chat that has since moved on to another Agent's. */
function passedItem(
  agentId: string,
  chatId: string,
  work: AgentWork,
): AgentItem {
  const left = leftWith(work);
  return {
    agentId,
    chatId,
    title: work.title ?? work.question,
    group: left ? "needs" : "recent",
    state: left ?? (work.request.state === "answered" ? "Replied" : "Stopped"),
    detail: work.question,
    at: work.asked_at,
    unseen: false,
    work,
    shared: true,
  };
}

function queuedItem(agentId: string, work: AgentWork): AgentItem {
  return {
    agentId,
    chatId: work.request.chat_id,
    title: work.title ?? work.question,
    group: "waiting",
    state: "Waiting",
    detail: work.question,
    at: work.asked_at,
    unseen: false,
    work,
  };
}

/** Where a discussion question was asked, such as "Payment retries · Document". */
export function askedPlace(work: AgentWork): string {
  const kind =
    work.ticket_reference ??
    (work.source.kind === "document"
      ? "Document"
      : work.source.kind === "attachment"
        ? "File"
        : work.source.kind === "plan"
          ? "Plan"
          : null);
  return [work.title, kind].filter(Boolean).join(" · ");
}

/** "38m 5s", "1h 4m": how long something has been going. */
export function elapsed(since: string, at: number): string {
  const seconds = Math.max(0, Math.floor((at - Date.parse(since)) / 1000));
  if (!Number.isFinite(seconds)) return "";
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${seconds % 60}s`;
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

/** A list row's time, with yesterday said as a word. */
export function dayTime(at: string) {
  const day = dayLabel(at);
  if (day === "Yesterday") return day;
  if (day !== "Today") return listTime(at);
  // Two figures for the hour, so the times of one list line up.
  return new Date(at).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** The Agent each Chat shows, by Chat ID; null where several share it. */
export function chatIdentities(agentChats: readonly AgentChats[]) {
  const byChat = new Map<string, string | null>();
  for (const entry of agentChats)
    for (const id of entry.chat_ids)
      byChat.set(id, byChat.has(id) ? null : entry.agent_id);
  // A Chat that was handed over belongs to one of them.
  for (const entry of agentChats)
    for (const id of entry.responsible_for) byChat.set(id, entry.agent_id);
  return byChat;
}
