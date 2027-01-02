import type { ChatSummary } from "@/features/chats/client";
import { needsYou as chatNeedsYou } from "@/features/chats/model";
import {
  askingChat as asking,
  chatTicketReferences as chatTickets,
  delegatedAnswer,
  olderReview,
} from "@/features/tickets/inboxModel";
export { asking, chatTickets };
import type { Attention } from "@/features/tickets/use-inbox-attention";
import type { Entry, NeedsInfoAttention } from "@/lib/api/inbox";
import type { TodayList } from "@/lib/api/today";

export type TodayAttentionRow =
  | { key: string; kind: "chat"; chat: ChatSummary; waitingSince: string }
  | { key: string; kind: "review"; entries: Entry[]; problem?: ChatSummary }
  | { key: string; kind: "run"; entry: Entry }
  | { key: string; kind: "needs-info"; question: NeedsInfoAttention };

const excludedProblems = new Set([
  "probe_failed",
  "not_subscription",
  "sign_in_unknown",
]);

export const activeWork = (chat: ChatSummary, now: number) =>
  chat.retention === "active" &&
  !chat.sub_agent &&
  !chat.planning &&
  !asking(chat) &&
  (chat.status.rank === "working" ||
    chat.status.rank === "monitoring" ||
    (chat.problem === "usage_limit" &&
      (Boolean(chat.continue_at) ||
        (chat.limit_resets_at ?? 0) * 1_000 > now)));

export function attentionTickets(row: TodayAttentionRow) {
  switch (row.kind) {
    case "needs-info":
      return new Set([row.question.reference]);
    case "chat":
      return chatTickets(row.chat);
    case "review":
      return new Set(row.entries.map(({ reference }) => reference));
    case "run":
      return new Set(row.entry.reference ? [row.entry.reference] : []);
  }
}

export function unreadReviewEntries(row: TodayAttentionRow) {
  return row.kind === "review"
    ? row.entries.filter((entry) => !entry.read)
    : row.kind === "run" && !row.entry.read
      ? [row.entry]
      : [];
}

export function needsReading(row: TodayAttentionRow) {
  return row.kind === "chat"
    ? row.chat.status.unseen
    : unreadReviewEntries(row).length > 0;
}

export function attentionRows(
  attention: Attention | null,
  day: string,
  now: number,
  deferred: (row: TodayAttentionRow) => boolean,
  workingTickets?: ReadonlySet<string>,
  todos: TodayList["rows"] = [],
) {
  if (!attention) return [];
  const working = attention.chats.filter((chat) => activeWork(chat, now));
  const activeTickets = new Set([
    ...(workingTickets ?? working.flatMap((chat) => [...chatTickets(chat)])),
    ...(attention.busyTickets ?? []),
  ]);
  const paused = new Set(
    attention.needsInfo?.map(({ reference }) => reference),
  );
  const occupied = new Set([...activeTickets, ...paused]);
  const waiting: TodayAttentionRow[] = (attention.needsInfo ?? []).map(
    (question) => ({
      key: `needs-info:${question.visit}`,
      kind: "needs-info",
      question,
    }),
  );
  const problems: ChatSummary[] = [];
  const runs: TodayAttentionRow[] = [];
  const reviews = new Map<
    string,
    Extract<TodayAttentionRow, { kind: "review" }>
  >();
  for (const chat of attention.waitingChats) {
    if (
      chat.retention !== "active" ||
      (chat.planning &&
        chat.status.rank !== "approval" &&
        !chat.handoff_waits) ||
      activeWork(chat, now)
    )
      continue;
    if (chat.problem && excludedProblems.has(chat.problem)) continue;
    if (!chatNeedsYou(chat.status)) continue;
    if ([...chatTickets(chat)].some((reference) => paused.has(reference)))
      continue;
    if (asking(chat)) {
      const row = {
        key: `chat:${chat.id}`,
        kind: "chat",
        chat,
        waitingSince: chat.updated_at,
      } as const;
      if (deferred(row)) continue;
      waiting.push(row);
      for (const reference of chatTickets(chat)) occupied.add(reference);
    } else problems.push(chat);
  }
  for (const entry of attention.entries) {
    if (entry.run_needs_you && !occupied.has(entry.reference)) {
      const row = { key: `run:${entry.id}`, kind: "run", entry } as const;
      if (!deferred(row)) runs.push(row);
      continue;
    }
    const cycle = entry.review_cycle;
    if (
      !cycle ||
      olderReview(entry, new Date(now)) ||
      (cycle.deferred_until && cycle.deferred_until > day) ||
      occupied.has(entry.reference)
    )
      continue;
    const key = cycle.plan_id ? `plan:${cycle.plan_id}` : `review:${cycle.id}`;
    const group = reviews.get(key);
    if (group) group.entries.push(entry);
    else reviews.set(key, { key, kind: "review", entries: [entry] });
  }
  const reviewed = new Map<
    string,
    Extract<TodayAttentionRow, { kind: "review" }>
  >();
  for (const row of reviews.values())
    for (const { reference } of row.entries) reviewed.set(reference, row);
  for (const chat of problems) {
    const row = {
      key: `chat:${chat.id}`,
      kind: "chat",
      chat,
      waitingSince: chat.updated_at,
    } as const;
    if (deferred(row)) continue;
    if (
      [...chatTickets(chat)].some((reference) => activeTickets.has(reference))
    )
      continue;
    const tiedReview = [...chatTickets(chat)]
      .map((ticket) => reviewed.get(ticket))
      .find(Boolean);
    if (tiedReview && !tiedReview.problem) tiedReview.problem = chat;
    else waiting.push(row);
  }
  const completed: TodayAttentionRow[] = [];
  for (const chat of attention.chats) {
    const answer = delegatedAnswer(chat, now, attention);
    if (
      !answer ||
      waiting.some((row) => row.key === `chat:${chat.id}`) ||
      [...chatTickets(chat)].some(
        (reference) => occupied.has(reference) || reviewed.has(reference),
      )
    )
      continue;
    const item = todos.find(({ todo }) => todo.id === chat.today_todo_id);
    if (item) {
      const { todo, source, tick } = item;
      const reversible =
        tick?.automatic &&
        tick.day === day &&
        todo.target.type === "record" &&
        todo.target.kind === "ticket" &&
        attention.openTodayTicketTodos?.has(todo.id);
      if (
        todo.deleted_at ||
        source.missing ||
        source.trashed ||
        source.archived ||
        (tick?.done && !reversible)
      )
        continue;
    }
    const row = {
      key: "chat:" + chat.id,
      kind: "chat",
      chat,
      waitingSince: answer.ended_at,
    } as const;
    if (deferred(row)) continue;
    completed.push(row);
  }
  waiting.push(
    ...runs.filter(
      (row) => row.kind === "run" && !reviewed.has(row.entry.reference),
    ),
  );
  waiting.sort((a, b) => Date.parse(waitingAt(a)) - Date.parse(waitingAt(b)));
  return [
    ...waiting,
    ...[...reviews.values(), ...completed].sort(
      (a, b) => Date.parse(waitingAt(b)) - Date.parse(waitingAt(a)),
    ),
  ];
}

export function waitingAt(row: TodayAttentionRow): string {
  if (row.kind === "needs-info") return row.question.since;
  if (row.kind === "chat") return row.waitingSince;
  if (row.kind === "run") return row.entry.timestamp;
  return row.entries.reduce(
    (latest, entry) =>
      Date.parse(entry.timestamp) > Date.parse(latest)
        ? entry.timestamp
        : latest,
    row.entries[0]!.timestamp,
  );
}

export function attentionTitle(row: TodayAttentionRow) {
  if (row.kind === "needs-info") return row.question.title;
  if (row.kind === "chat") return row.chat.title;
  if (row.kind === "run") return row.entry.title;
  return row.entries.length > 1
    ? (row.entries[0]!.review_cycle?.plan_name ?? row.entries[0]!.title)
    : row.entries[0]!.title;
}

export function tomorrowOf(day: string) {
  const date = new Date(`${day}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + 1);
  return date.toISOString().slice(0, 10);
}
