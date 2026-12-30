import { startOfLocalDay } from "@/lib/format";
import { describeChange } from "./history-sentence";
import { providerName, type SourceEntry } from "@/lib/api/sources";
import { progressBrief } from "./progress-brief";
export type { Entry } from "@/lib/api/inbox";
import type { Entry } from "@/lib/api/inbox";
export { ticketUnavailable } from "./ticket-availability";
export {
  needsYou,
  sameTransition,
  waitingChats,
  type AttentionContext,
} from "./inbox-attention-model";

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

export type AttentionGroup = "Needs you" | "Updates" | "Earlier";

export function attentionGroup(
  entry: { read: boolean; timestamp: string },
  now: Date,
): AttentionGroup {
  return entry.read && dayGroup(entry.timestamp, now) !== "Today"
    ? "Earlier"
    : "Updates";
}
