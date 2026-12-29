import type { Entry as HistoryEntry } from "@/lib/api/history";
import { startOfLocalDay } from "@/lib/format";
import { describeChange } from "./history-sentence";
import { providerName, type SourceEntry } from "@/lib/api/sources";
import { progressBrief } from "./progress-brief";
export type { Entry } from "@/lib/api/inbox";
import type { Entry } from "@/lib/api/inbox";
import type { Ticket } from "@/lib/api/client";
import type { ChatStatus, ChatSummary } from "@/features/chats/client";
import { needsYou as chatNeedsYou } from "@/features/chats/model";

/**
 * Why the Ticket an Inbox entry names cannot be changed, or null when it can:
 * `undefined` is a Ticket not read yet, `null` one the core says is gone.
 * A reminder is the person's own and does not change the Ticket, so
 * `allowTrashed` lets a Ticket in Trash keep one (spec 4.6; the core allows it).
 */
export function ticketUnavailable(
  record: Ticket | null | undefined,
  { allowTrashed = false }: { allowTrashed?: boolean } = {},
): string | null {
  if (record === undefined) return "The Ticket is still loading.";
  if (record === null) return "The Ticket no longer exists.";
  return record.trashed && !allowTrashed
    ? "Restore the Ticket to reply or change it."
    : null;
}

/** A recognized closure is recorded by the owning source. */
export function reviewClosingSource(ticket: Ticket | null | undefined) {
  const source = ticket?.source;
  return source?.ownership === "external" && !source.closure_unrecognized
    ? source
    : null;
}

export function reviewCompletionReason(
  ticket: Ticket | null | undefined,
  reviewNumber: number | undefined,
): string | null {
  const unavailable = ticketUnavailable(ticket);
  if (unavailable) return unavailable;
  if (ticket?.status !== "In review") return "This review is already resolved.";
  if (
    reviewNumber === undefined ||
    ticket.status_history_number !== reviewNumber
  )
    return "This Inbox entry is for an earlier review.";
  const source = reviewClosingSource(ticket);
  if (source) return `Open on ${source.provider_name} to close this Ticket.`;
  if (
    ticket.source?.ownership === "external" &&
    (ticket.source.status_locked ||
      !ticket.source.status_choices.includes("Done"))
  )
    return "The source does not allow moving this Ticket to Done.";
  return null;
}

export type DayGroup = "Today" | "Yesterday" | "Earlier";

/** What kind of thing happened, in words suitable for an accessible name. */
export function entryNoun(entry: Entry): string {
  if (entry.kind === "reminder") return "reminder";
  if (entry.kind === "activity") return "update";
  if (entry.kind === "automation_run") return "run";
  return "change";
}

/** A plain-language summary. Internal event keys never appear in it. */
export function summarize(
  entry: Entry,
  sources: readonly SourceEntry[] = [],
): string {
  // A run that needs attention: its Automation, then why.
  if (entry.kind === "automation_run" && entry.run_needs_you)
    return `This run didn’t finish.${entry.to_value ? ` ${entry.to_value}` : ""}`;
  if (entry.kind === "automation_run")
    return `${entry.editing_agent ?? "An Automation"} needs attention${
      entry.to_value && `: ${entry.to_value}`
    }`;
  const base =
    entry.kind === "reminder"
      ? "Your reminder is due"
      : entry.kind === "activity"
        ? entry.deleted
          ? "Update deleted"
          : `New update: ${progressBrief(entry.to_value)}`
        : describeChange(
            entry.kind,
            entry.from_project_status?.name ?? entry.from_value,
            entry.to_project_status?.name ?? entry.to_value,
            {
              project: () => undefined,
              plan: () => undefined,
              source: (id) => providerName(id, sources),
            },
          );
  return entry.editing_agent
    ? `${base} · ${providerName(entry.editing_agent, sources)}`
    : base;
}

/** Group by local calendar day relative to `now`. */
export function dayGroup(timestamp: string, now: Date): DayGroup {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return "Earlier";
  const today = startOfLocalDay(now);
  const day = startOfLocalDay(date);
  if (day >= today) return "Today";
  const yesterday = startOfLocalDay(new Date(today - 1));
  return day >= yesterday ? "Yesterday" : "Earlier";
}

export function groupEntries<T extends { timestamp: string }>(
  entries: T[],
  now: Date,
): { group: DayGroup; entries: T[] }[] {
  const groups: { group: DayGroup; entries: T[] }[] = [];
  for (const entry of entries) {
    const group = dayGroup(entry.timestamp, now);
    const last = groups[groups.length - 1];
    if (last?.group === group) last.entries.push(entry);
    else groups.push({ group, entries: [entry] });
  }
  return groups;
}

/** Time of day for today and yesterday, the date for anything older. */
export function entryTime(timestamp: string, group: DayGroup): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return timestamp;
  return group === "Earlier"
    ? date.toLocaleDateString(undefined, { month: "short", day: "numeric" })
    : date.toLocaleTimeString(undefined, {
        hour: "numeric",
        minute: "2-digit",
      });
}

export type SnoozeChoice = "hour" | "tomorrow";

export const snoozeChoices: { value: SnoozeChoice; label: string }[] = [
  { value: "hour", label: "In 1 hour" },
  { value: "tomorrow", label: "Tomorrow" },
];

/** The instant a snooze choice resolves to; tomorrow morning is 9:00 local time. */
export function snoozeInstant(choice: SnoozeChoice, now: Date): string {
  if (choice === "hour") return new Date(now.getTime() + 3600000).toISOString();
  return new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate() + 1,
    9,
    0,
  ).toISOString();
}

export type AttentionContext = {
  busyTickets?: ReadonlySet<string>;
  closedChatTickets?: ReadonlySet<string>;
  closedTodayTodos?: ReadonlySet<string>;
  openTodayTicketTodos?: ReadonlySet<string>;
  statuses: ReadonlyMap<string, string>;
  /** The Project status each reviewed ticket shows now. */
  projectStatuses?: ReadonlyMap<
    string,
    { id: string; name: string; color: string }
  >;
  /** Explicit device-local Undo restores one original review against an exact host transition. */
  restoredReviews?: ReadonlyMap<number, HistoryEntry>;
  reminders: ReadonlyMap<string, string | null>;
  latestStatusChanges: ReadonlyMap<string, HistoryEntry>;
  reviewEntryIds?: ReadonlyMap<string, number | null>;
};
const WEEK_MS = 7 * 24 * 60 * 60 * 1000;

export function olderReview(entry: Entry, now: Date) {
  return (
    !!entry.review_cycle &&
    now.getTime() - Date.parse(entry.timestamp) > WEEK_MS
  );
}

export const askingChat = (chat: ChatSummary) =>
  chat.status.rank === "approval" ||
  (chat.status.rank === "question" && chat.problem !== "uncertain_delivery");

export function chatTicketReferences(chat: ChatSummary) {
  return new Set([
    ...chat.tickets.map(({ reference }) => reference),
    ...(chat.first_ticket ? [chat.first_ticket] : []),
  ]);
}

export function delegatedAnswer(
  chat: ChatSummary,
  now: number,
  {
    closedChatTickets,
    closedTodayTodos,
  }: Pick<AttentionContext, "closedChatTickets" | "closedTodayTodos">,
) {
  if (
    chat.retention !== "active" ||
    chat.planning ||
    chat.sub_agent ||
    !chat.today_answer ||
    !(chat.today_todo_id || chat.tracked_main_turn) ||
    (chat.today_todo_id && closedTodayTodos?.has(chat.today_todo_id)) ||
    !(now - Date.parse(chat.today_answer.ended_at) < WEEK_MS)
  )
    return undefined;
  // Ticket changes can reach the Inbox before the Chat summary refreshes.
  const closed = closedChatTickets
    ? [...chatTicketReferences(chat)].some((ref) => closedChatTickets.has(ref))
    : chat.tickets.some(({ status }) =>
        ["Done", "Canceled", "Duplicate", "In review"].includes(status),
      );
  return closed ? undefined : chat.today_answer;
}

type InboxProjection = AttentionContext & {
  entries: Entry[];
  waitingChats: ChatSummary[];
  chats: ChatSummary[];
};

function busyInboxTickets(
  chats: readonly ChatSummary[],
  references: ReadonlySet<string> | undefined,
  now: number,
) {
  const busy = new Set(
    chats
      .filter(
        (chat) =>
          chat.retention === "active" &&
          !chat.planning &&
          !chat.sub_agent &&
          !askingChat(chat) &&
          (chat.status.rank === "working" ||
            chat.status.rank === "monitoring" ||
            (chat.problem === "usage_limit" &&
              (chat.continue_at || (chat.limit_resets_at ?? 0) * 1000 > now))),
      )
      .flatMap((chat) => [...chatTicketReferences(chat)]),
  );
  for (const reference of references ?? []) busy.add(reference);
  return busy;
}

export function projectInboxAttention(attention: InboxProjection, now: number) {
  const waiting = attention.waitingChats.filter(
    (chat) =>
      chat.retention !== "trashed" &&
      (!chat.planning || chat.status.rank === "approval") &&
      !["probe_failed", "not_subscription", "sign_in_unknown"].includes(
        chat.problem ?? "",
      ) &&
      !(
        chat.problem === "usage_limit" &&
        (chat.continue_at || (chat.limit_resets_at ?? 0) * 1000 > now)
      ),
  );
  const questions = new Set(
    waiting
      .filter(askingChat)
      .flatMap((chat) => [...chatTicketReferences(chat)]),
  );
  const busy = busyInboxTickets(attention.chats, attention.busyTickets, now);
  const instant = new Date(now);
  const reviews = new Map(
    attention.entries.flatMap((entry) => {
      const cycle = entry.review_cycle;
      return cycle &&
        !questions.has(entry.reference) &&
        !busy.has(entry.reference) &&
        !olderReview(entry, instant)
        ? [
            [
              entry.reference,
              cycle.plan_id ? `plan:${cycle.plan_id}` : `review:${cycle.id}`,
            ] as const,
          ]
        : [];
    }),
  );
  const entries = attention.entries.filter((entry) => {
    if (
      (!entry.review_cycle || olderReview(entry, new Date(now))) &&
      !entry.run_needs_you
    )
      return true;
    return (
      !questions.has(entry.reference) &&
      !busy.has(entry.reference) &&
      (!entry.run_needs_you || !reviews.has(entry.reference))
    );
  });
  const mergedProblems = new Set<string>();
  const waitingChats = waiting.filter((chat) => {
    if (askingChat(chat)) return true;
    const tickets = [...chatTicketReferences(chat)];
    if (tickets.some((reference) => busy.has(reference))) return false;
    const review = tickets
      .map((reference) => reviews.get(reference))
      .find((group) => group && !mergedProblems.has(group));
    if (!review) return true;
    mergedProblems.add(review);
    return false;
  });
  const occupied = new Set([...questions, ...busy, ...reviews.keys()]);
  const waitingIds = new Set(waitingChats.map(({ id }) => id));
  for (const chat of attention.chats) {
    if (
      !delegatedAnswer(chat, now, attention) ||
      waitingIds.has(chat.id) ||
      [...chatTicketReferences(chat)].some((reference) =>
        occupied.has(reference),
      )
    )
      continue;
    waitingChats.push(chat);
    waitingIds.add(chat.id);
  }
  return {
    entries,
    waitingChats,
    needsCount: countInboxNeeds(
      entries,
      waitingChats,
      attention,
      instant,
      busy,
    ),
  };
}

export function countInboxNeeds(
  entries: readonly Entry[],
  chats: readonly ChatSummary[],
  context: AttentionContext & { chats?: readonly ChatSummary[] },
  now: Date,
  busy = busyInboxTickets(
    context.chats ?? [],
    context.busyTickets,
    now.getTime(),
  ),
) {
  const occupied = new Set(busy);
  for (const chat of chats) {
    for (const reference of chatTicketReferences(chat)) occupied.add(reference);
  }
  for (const entry of entries) {
    if (entry.kind !== "reminder" && needsYou(entry, context, now))
      occupied.add(entry.reference);
  }
  return chats.length + countAttentionEntries(entries, context, now, occupied);
}

function countAttentionEntries(
  entries: readonly Entry[],
  context: AttentionContext,
  now: Date,
  occupied: ReadonlySet<string>,
) {
  const keys = new Set<string>();
  for (const entry of entries) {
    if (!needsYou(entry, context, now)) continue;
    if (entry.kind === "reminder") {
      if (!occupied.has(entry.reference))
        keys.add(`reminder:${entry.reference}`);
      continue;
    }
    const plan = entry.review_cycle?.plan_id;
    keys.add(plan ? `plan:${plan}` : `entry:${entry.id}`);
  }
  return keys.size;
}

export type AttentionGroup = "Needs you" | "Updates" | "Earlier";

/** Attribution names an agent only when supplied; absence never establishes a human. */
export function needsYou(
  entry: Entry,
  context: AttentionContext,
  now: Date,
): boolean {
  if (entry.kind === "automation_run") return entry.run_needs_you === true;
  if (entry.review_cycle) return !olderReview(entry, now);
  if (entry.kind === "status") {
    // Local changes stay in history even when they do not notify the Inbox.
    // An old review must not become urgent again in a later review cycle.
    const currentId = context.reviewEntryIds?.get(entry.reference);
    if (currentId !== undefined)
      return (
        entry.to_value === "In review" &&
        entry.editing_agent !== null &&
        entry.editing_agent !== "local-person" &&
        context.statuses.get(entry.reference) === "In review" &&
        (entry.id === currentId ||
          context.restoredReviews?.has(entry.id) === true)
      );
    const latest = context.latestStatusChanges.get(entry.reference);
    return (
      entry.to_value === "In review" &&
      entry.editing_agent !== null &&
      entry.editing_agent !== "local-person" &&
      context.statuses.get(entry.reference) === "In review" &&
      latest?.to_value === "In review" &&
      ((latest.editing_agent === entry.editing_agent &&
        new Date(entry.timestamp).getTime() >=
          new Date(latest.timestamp).getTime()) ||
        (!!context.restoredReviews?.get(entry.id) &&
          sameTransition(latest, context.restoredReviews.get(entry.id)!)))
    );
  }
  if (entry.kind === "reminder") {
    const due = context.reminders.get(entry.reference);
    return (
      !!due &&
      due === entry.to_value &&
      new Date(due).getTime() <= now.getTime()
    );
  }
  return false;
}

export function attentionGroup(
  entry: { read: boolean; timestamp: string },
  now: Date,
): AttentionGroup {
  return entry.read && dayGroup(entry.timestamp, now) !== "Today"
    ? "Earlier"
    : "Updates";
}

/** Chats waiting on the person: the Chat overview's own rule, deduplicated by Chat ID in first-seen order. */
export function waitingChats<T extends { id: string; status: ChatStatus }>(
  chats: T[],
): T[] {
  const seen = new Set<string>();
  const waiting: T[] = [];
  for (const chat of chats) {
    if (!chatNeedsYou(chat.status) || seen.has(chat.id)) continue;
    seen.add(chat.id);
    waiting.push(chat);
  }
  return waiting;
}

/** Exact host transition identity for an explicitly restored review, without rewriting attribution. */
export function sameTransition(first: HistoryEntry, second: HistoryEntry) {
  return (
    first.kind === second.kind &&
    first.from_value === second.from_value &&
    first.to_value === second.to_value &&
    first.timestamp === second.timestamp &&
    first.editing_agent === second.editing_agent
  );
}
