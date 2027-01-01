import type { FieldType } from "@/lib/api/client";
import type { Entry } from "@/lib/api/history";
import { formatDay, formatNumber, shortLink } from "./fields";

type Lookups = {
  /** Resolve a Project or Plan id to its name; unknown ids fall through. */
  project: (id: string) => string | undefined;
  plan: (id: string) => string | undefined;
  source?: (id: string) => string;
  ticketType?: (id: string) => string | undefined;
  /** What a field holds; unknown once no Project has it. */
  fieldType?: (id: string) => FieldType | undefined;
};

/** A field's stored value, as its row writes it. */
function fieldText(type: FieldType | undefined, value: string): string {
  if (!value) return "";
  if (type === "date") return formatDay(value);
  if (type === "number") return formatNumber(Number(value));
  if (type === "checkbox") return "Yes";
  return type === "link" ? shortLink(value) : value;
}

function fieldChange(name: string, from: string, to: string): string {
  if (!to) return `${name} cleared`;
  return from ? `${name}: ${from} → ${to}` : `${name}: ${to}`;
}

const quote = (value: string) => `“${value}”`;

const noLookups: Lookups = {
  project: () => undefined,
  plan: () => undefined,
};

/** Plain-language sentence for one recorded change, never an event key. */
export function historySentence(entry: Entry, lookups: Lookups): string {
  if (entry.kind.startsWith("field:")) {
    const type = lookups.fieldType?.(entry.kind.slice("field:".length));
    return fieldChange(
      entry.field?.name ?? "A field",
      fieldText(type, entry.from_value),
      fieldText(type, entry.to_value),
    );
  }
  // The values are Agent IDs; the entry names the Agents it knows.
  const named = (
    value: string,
    agent: string | undefined,
    status: { name: string } | undefined,
  ) =>
    entry.kind === "assigned_agent" && value
      ? (agent ?? "an unknown Agent")
      : (status?.name ?? value);
  return describeChange(
    entry.kind,
    named(entry.from_value, entry.from_agent, entry.from_project_status),
    named(entry.to_value, entry.to_agent, entry.to_project_status),
    entry.kind === "type"
      ? {
          ...lookups,
          ticketType: (id) =>
            id === entry.from_value ? entry.from_type : entry.to_type,
        }
      : lookups,
  );
}

/**
 * The one place that words a change of `kind` from one value to another. The
 * ticket's Activity and the Inbox both read it, so they never disagree.
 */
export function describeChange(
  kind: string,
  from: string,
  to: string,
  lookups: Lookups = noLookups,
): string {
  const addedOrRemoved = (added: string, removed: string) =>
    to ? `${added} ${to}` : `${removed} ${from}`;
  switch (kind) {
    case "status":
      return `Status ${from} → ${to}`;
    case "project": {
      const name = (id: string) => lookups.project(id) ?? id;
      return from && to
        ? `Project changed from ${name(from)} to ${name(to)}`
        : to
          ? `Project set to ${name(to)}`
          : `Removed from project ${name(from)}`;
    }
    case "type": {
      const name = (id: string) =>
        lookups.ticketType?.(id) ?? "an unavailable type";
      return !to
        ? "Ticket type cleared"
        : from
          ? `Ticket type changed from ${name(from)} to ${name(to)}`
          : `Ticket type set to ${name(to)}`;
    }
    case "assigned_agent":
      return from && to
        ? `Agent changed from ${from} to ${to}`
        : to
          ? `Assigned to ${to}`
          : `Unassigned from ${from}`;
    case "plan": {
      const name = (id: string) => lookups.plan(id) ?? id;
      return from && to
        ? `Plan changed from ${name(from)} to ${name(to)}`
        : to
          ? `Plan set to ${name(to)}`
          : "Plan cleared";
    }
    case "parent":
      return from && to
        ? `Parent changed from ${from} to ${to}`
        : to
          ? `Parent set to ${to}`
          : `Removed from parent ${from}`;
    case "dependency":
      return addedOrRemoved("Blocked by", "No longer blocked by");
    case "tag":
      return from && to
        ? `Changed tag from ${from} to ${to}`
        : addedOrRemoved("Added tag", "Removed tag");
    case "relationship:child":
      return addedOrRemoved("Added subticket", "Removed subticket");
    case "relationship:blocks":
      return addedOrRemoved("Now blocks", "No longer blocks");
    case "relationship:related":
      return addedOrRemoved("Linked as related to", "Unlinked from related");
    case "relationship:discovery":
      return to
        ? `Discovered ${to} while working on this`
        : `No longer marked as discovering ${from}`;
    case "relationship:discovered-while":
      return addedOrRemoved(
        "Discovered while working on",
        "No longer marked as discovered while working on",
      );
    case "relationship:duplicate":
      return from && to
        ? `Duplicate of changed from ${from} to ${to}`
        : to
          ? `Marked as duplicate of ${to}`
          : `No longer a duplicate of ${from}`;
    case "evidence":
      return !from
        ? `Added evidence ${quote(to)}`
        : !to
          ? `Removed evidence ${quote(from)}`
          : from === to
            ? `Updated evidence ${quote(to)}`
            : `Renamed evidence ${quote(from)} to ${quote(to)}`;
    case "external_duplicate":
      return from && to
        ? `Its source now names ${to} as the original, not ${from}`
        : to
          ? `Its source named ${to} as the original`
          : `Its source no longer names ${from} as the original`;
    case "source_import":
      return `Imported from ${to}${from ? ` as ${from}` : ""}`;
    case "source_unavailable":
      return `Source unavailable (${to.replaceAll("_", " ")})`;
    case "publication_unresolved":
      return `Publish to ${to} — no response, outcome unknown`;
    case "publication":
      return to === "not created"
        ? "Confirmed that nothing was created by the earlier publication attempt"
        : "Publication attempt updated";
    case "ownership":
      return `Took ownership from ${lookups.source?.(from) ?? from}; the ticket is now local`;
    case "source":
      return from === "attached"
        ? `Linked to ${to} after an uncertain publication`
        : `Published to ${to}`;
    case "sync_dependency_removed":
      // `from` is the other ticket; `to` says which way the dropped edge ran.
      return `Sync removed ${quote(`${to === "blocks" ? "blocks" : "blocked by"} ${from}`)}; it would have made a loop`;
    case "sync_parent_removed":
      // `from` is the other ticket; `to` says what it was to this one.
      return `Sync removed ${quote(`${to === "child" ? "subticket" : "parent"} ${from}`)}; it would have made a loop`;
    case "trash":
      return to === "trashed" ? "Moved to Trash" : "Restored from Trash";
    default:
      return "Ticket updated";
  }
}

/** Kinds whose additions made together read as one change. */
const groupedKinds = new Set(["evidence", "relationship:child"]);

/** Whether an entry only adds a value, so it can share a row with its siblings. */
export function isAddition(entry: Entry): boolean {
  return groupedKinds.has(entry.kind) && !entry.from_value && !!entry.to_value;
}

/** One sentence for several additions of one kind made together. */
export function describeAdditions(kind: string, values: string[]): string {
  const named = kind === "evidence" ? values.map(quote) : values;
  const list =
    named.length < 2
      ? named.join("")
      : `${named.slice(0, -1).join(", ")} and ${named.at(-1)}`;
  return kind === "evidence"
    ? `Added evidence ${list}`
    : `Added subtickets ${list}`;
}

/** A compact inventory of actual records; full values and attribution expand below. */
export function changeSummary(changes: Entry[]): string {
  const counts = new Map<string, number>();
  for (const entry of changes) {
    const kind =
      entry.kind === "dependency" ||
      entry.kind === "parent" ||
      entry.kind.startsWith("relationship:") ||
      entry.kind.startsWith("sync_")
        ? "link"
        : entry.kind;
    counts.set(kind, (counts.get(kind) ?? 0) + 1);
  }
  const parts = [...counts].map(([kind, count]) => {
    if (kind === "evidence")
      return `${count} ${count === 1 ? "piece" : "pieces"} of evidence`;
    if (kind === "link") return `${count} ${count === 1 ? "link" : "links"}`;
    if (kind === "status") {
      const change = changes.find((entry) => entry.kind === "status");
      return `status to ${change?.to_project_status?.name ?? change?.to_value}`;
    }
    if (kind === "plan") return "Plan";
    if (kind === "assigned_agent") return "Agent";
    if (kind === "type") return "ticket type";
    if (kind.startsWith("field:"))
      return (
        changes.find((entry) => entry.kind === kind)?.field?.name ?? "field"
      );
    if (kind === "project") return "project";
    if (kind === "tag") return `${count} ${count === 1 ? "tag" : "tags"}`;
    if (kind === "trash")
      return changes.find((entry) => entry.kind === "trash")?.to_value ===
        "trashed"
        ? "moved to Trash"
        : "restored from Trash";
    if (kind === "ownership") return "ownership";
    if (kind === "external_duplicate") return "duplicate";
    if (kind.startsWith("source") || kind.startsWith("publication"))
      return "source";
    return `${count} ${count === 1 ? "other change" : "other changes"}`;
  });
  return `${changes.length} ${changes.length === 1 ? "change" : "changes"}: ${parts.join(", ")}`;
}
