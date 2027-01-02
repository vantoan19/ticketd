import { formatTime, startOfLocalDay } from "@/lib/format";
import type { SyncPendingItem } from "@/lib/sync-api";
import type { ConflictField, RecordKind } from "@/lib/sync-review-api";

/** What the text after a record's header is called: a ticket's is its Description. */
const BODY_LABELS: Partial<Record<RecordKind, string>> = {
  ticket: "Description",
  automation_agent: "Instructions",
  automation: "Trigger and steps",
  ticket_tag_layout: "Groups and membership",
};

export function syncRecordTitle({
  kind,
  title,
}: Pick<SyncPendingItem, "kind" | "title">): string {
  return kind === "workspace_instructions" ? "Agent guide" : title;
}

export function fieldLabel(kind: RecordKind, field: string): string {
  if (kind === "workspace_instructions" && field === "guide")
    return "Guide in use";
  if (kind === "project" && field === "workflow_guide") return "Agent guide";
  if (kind === "discussion" && field === "anchor") return "Passage";
  if (kind === "discussion" && field === "resolved_at") return "Resolved";
  if (kind === "discussion" && field === "pinned") return "Location in File";
  if (kind === "document" && field === "instruction_mode")
    return "How it applies";
  if (field === "body") return BODY_LABELS[kind] ?? "Text";
  if (kind === "ticket" && field === "assigned_agent") return "Agent";
  if (
    kind === "ticket" &&
    (field === "type" || field === "ticket_classification")
  )
    return "Ticket type";
  if (kind === "ticket" && field === "status_visit") return "Workflow visit";
  const words = field.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** "Status and Description", "Title, Status and Description". */
export function fieldList(
  kind: RecordKind,
  fields: string[],
  labels?: Record<string, string>,
): string {
  const names = fields.map(
    (field) => labels?.[field] ?? fieldLabel(kind, field),
  );
  return names.length < 2
    ? names.join("")
    : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
}

/** Today, Yesterday, or the calendar date of a timestamp's local day. */
export function dayLabel(timestamp: string, now: Date): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return timestamp;
  const today = startOfLocalDay(now);
  const day = startOfLocalDay(date);
  if (day === today) return "Today";
  if (day === startOfLocalDay(new Date(today - 1))) return "Yesterday";
  return date.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

/** "Today at 6:31 PM". */
export function dayTime(timestamp: string, now: Date): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return timestamp;
  return `${dayLabel(timestamp, now)} at ${formatTime(date)}`;
}

/**
 * The label of a field in review. One inside an Activity or Implementation
 * evidence names that section, because its key is only the section's id.
 */
export function conflictLabel(
  kind: RecordKind,
  { field, section, label }: Pick<ConflictField, "field" | "section" | "label">,
  now: Date,
): string {
  if (!section) return label ?? fieldLabel(kind, field);
  const inner = field.slice(field.indexOf(":") + 1);
  const what = inner === "body" ? "text" : inner.replaceAll("_", " ");
  if (section.kind === "evidence")
    return `Implementation evidence${section.name ? ` “${section.name}”` : ""}: ${what}`;
  if (section.kind === "plan_event") return `Plan event: ${what}`;
  if (section.kind === "artifact_version") return `Artifact version: ${what}`;
  if (section.kind === "artifact_choice")
    return `Artifact version choice: ${what}`;
  if (section.kind === "artifact_acceptance")
    return `Artifact acceptance: ${what}`;
  if (section.kind === "artifact_grouping") return `Artifact grouping: ${what}`;
  if (section.kind === "artifact_release") return `Artifact release: ${what}`;
  if (section.kind === "comment") return `Comment: ${what}`;
  if (section.kind === "outcome") return `Outcome: ${what}`;
  return `Activity${section.reported_at ? ` from ${dayLabel(section.reported_at, now)}` : ""}: ${what}`;
}
