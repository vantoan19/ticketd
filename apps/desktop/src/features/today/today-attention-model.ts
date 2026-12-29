import type { ChatSummary } from "@/features/chats/client";
import { needsYou as chatNeedsYou } from "@/features/chats/model";
import { olderReview } from "@/features/tickets/inboxModel";
import type { Attention } from "@/features/tickets/use-inbox-attention";
import type { Entry } from "@/lib/api/inbox";

export type TodayAttentionRow =
  | { key: string; kind: "chat"; chat: ChatSummary; waitingSince: string }
  | { key: string; kind: "review"; entries: Entry[]; problem?: ChatSummary }
  | { key: string; kind: "run"; entry: Entry };

const excludedProblems = new Set([
  "probe_failed",
  "not_subscription",
  "sign_in_unknown",
]);

export const asking = (chat: ChatSummary) =>
  chat.status.rank === "approval" ||
  (chat.status.rank === "question" && chat.problem !== "uncertain_delivery");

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

export function chatTickets(chat: ChatSummary) {
  return new Set([
    ...chat.tickets.map(({ reference }) => reference),
    ...(chat.first_ticket ? [chat.first_ticket] : []),
  ]);
}

export function attentionTickets(row: TodayAttentionRow) {
  switch (row.kind) {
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
) {
  if (!attention) return [];
  const working = attention.chats.filter((chat) => activeWork(chat, now));
  const activeTickets =
    workingTickets ??
    new Set(working.flatMap((chat) => [...chatTickets(chat)]));
  const occupied = new Set(activeTickets);
  const waiting: TodayAttentionRow[] = [];
  const problems: ChatSummary[] = [];
  const runs: TodayAttentionRow[] = [];
  const reviews = new Map<
    string,
    Extract<TodayAttentionRow, { kind: "review" }>
  >();
  for (const chat of attention.waitingChats) {
    if (
      chat.retention !== "active" ||
      (chat.planning && chat.status.rank !== "approval") ||
      activeWork(chat, now)
    )
      continue;
    if (chat.problem && excludedProblems.has(chat.problem)) continue;
    if (!chatNeedsYou(chat.status)) continue;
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
  for (const chat of attention.chats) {
    if (
      chat.retention !== "active" ||
      chat.planning ||
      chat.sub_agent ||
      !chat.today_answer ||
      (!chat.today_todo_id && !chat.tracked_main_turn) ||
      now - Date.parse(chat.today_answer.ended_at) >= 7 * 86_400_000 ||
      chat.tickets.some(({ status }) =>
        ["Done", "Canceled", "Duplicate", "In review"].includes(status),
      ) ||
      [...chatTickets(chat)].some(
        (reference) => occupied.has(reference) || reviewed.has(reference),
      )
    )
      continue;
    const row = {
      key: "chat:" + chat.id,
      kind: "chat",
      chat,
      waitingSince: chat.today_answer.ended_at,
    } as const;
    if (deferred(row)) continue;
    waiting.push(row);
    for (const reference of chatTickets(chat)) occupied.add(reference);
  }
  waiting.push(
    ...runs.filter(
      (row) => row.kind === "run" && !reviewed.has(row.entry.reference),
    ),
  );
  waiting.sort((a, b) => Date.parse(waitingAt(a)) - Date.parse(waitingAt(b)));
  return [
    ...waiting,
    ...[...reviews.values()].sort(
      (a, b) => Date.parse(waitingAt(b)) - Date.parse(waitingAt(a)),
    ),
  ];
}

export function waitingAt(row: TodayAttentionRow): string {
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
