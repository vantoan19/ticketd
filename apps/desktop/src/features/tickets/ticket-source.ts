import type {
  BrowseTicket,
  DuplicateTarget,
  Project,
  ProjectStatusColumn,
  Ticket,
  ExternalSource,
} from "@/lib/api/client";
import {
  NEEDS_INFO_STATUS_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import type { SourceEntry } from "@/lib/api/sources";
import { ticketStatuses, type TicketStatus } from "@/lib/statuses";
import {
  statusChoices,
  statusColumnsFor,
  type BoardColumnSpec,
} from "./board-columns";

/** External choices come from the core; retained provenance does not imply ownership. */
export function ticketStatusChoices(
  ticket: Pick<BrowseTicket, "source">,
): readonly string[] {
  return ticket.source?.ownership === "external"
    ? ticket.source.status_choices
    : ticketStatuses;
}

/**
 * Who a change is attributed to. A change that came from a source is recorded
 * under the provider's id; it reads as the source, never as an editing agent.
 */
export function attribution(
  agent: string,
  sources: readonly SourceEntry[],
): string {
  const entry = sources.find(({ source }) => source.provider === agent);
  return entry ? `Changed on ${entry.source.name}` : agent;
}

/** A compact row's step can identify its workflow without reading a full Ticket. */
export function ticketWorkflowColumns(
  ticket: Pick<BrowseTicket, "project_id" | "project_status" | "place">,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[],
  workflows?: readonly Workflow[],
) {
  const owned = ticket.place
    ? workflows?.find(({ id }) => id === ticket.place?.workflow.id)
    : ticket.project_status &&
      workflows?.find(({ steps }) =>
        steps.some(({ id }) => id === ticket.project_status?.id),
      );
  return (
    owned?.steps ??
    statusColumnsFor(ticket.project_id, projects, workspaceStatuses)
  );
}

/**
 * The ticket's named statuses or built-in kinds, filtered by its source.
 */
export function ticketStatusOptions(
  ticket: BrowseTicket,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[],
  workflows?: readonly Workflow[],
): readonly BoardColumnSpec[] {
  const waiting = ticket.project_status?.id === NEEDS_INFO_STATUS_ID;
  const kinds = ticketStatusChoices(ticket).filter(
    (kind) => !waiting || kind === "Canceled" || kind === "Duplicate",
  );
  const statuses = ticketWorkflowColumns(
    ticket,
    projects,
    workspaceStatuses,
    workflows,
  );
  if (waiting || !statuses?.length)
    return kinds.map((kind) => ({
      id: kind,
      kind: kind as TicketStatus,
      name: kind,
    }));
  return statusChoices(statuses, ticket.status).filter(({ kind }) =>
    kinds.includes(kind),
  );
}

/** The source of a ticket the provider currently owns; null for local tickets. */
export function externalSource(ticket: Ticket): ExternalSource | null;
export function externalSource(
  ticket: BrowseTicket,
): NonNullable<BrowseTicket["source"]> | null;
export function externalSource(ticket: BrowseTicket) {
  return ticket.source?.ownership === "external" ? ticket.source : null;
}

/** A formatted place can be shown separately. Otherwise show the issue's full reference. */
export function sourceReference(
  source: Pick<ExternalSource, "place_label" | "place" | "number" | "display">,
): {
  place?: string;
  label: string;
} {
  const place = source.place_label;
  return place && place !== source.place && source.number
    ? { place, label: source.number }
    : { label: source.display };
}

/** Where the issue lives, from the provider's presentation. */
export function sourceLocation(source: ExternalSource): string {
  const { place, label } = sourceReference(source);
  return place ? `${place} ${label}` : label;
}

/** An unavailable ticket without a working local route has no retry action. */
export function connectionUnavailableText(
  source: ExternalSource,
): string | null {
  switch (source.unavailable?.code) {
    case "connection_removed":
      return "Connection removed";
    case "not_configured":
      return `${source.provider_name} isn't connected on this desktop`;
    default:
      return null;
  }
}

/** The source state and the tone of its dot in the description header. */
export function sourceState(source: ExternalSource): {
  text: string;
  tone: "positive" | "attention" | null;
} {
  if (source.unavailable)
    return {
      text: connectionUnavailableText(source) ?? "Source unavailable",
      tone: "attention",
    };
  const { category, name } = source.state;
  const categoryLabel = {
    open: "Open",
    completed: "Completed",
    not_planned: "Not planned",
    duplicate: "Duplicate",
    unknown: "Unrecognized state",
  }[category];
  const label = name?.trim() || categoryLabel;
  const qualifier =
    category !== "open" && label.toLowerCase() !== categoryLabel.toLowerCase()
      ? ` (${categoryLabel.toLowerCase()})`
      : "";
  return {
    text: `${label}${qualifier}`,
    tone:
      category === "open"
        ? "positive"
        : category === "unknown"
          ? "attention"
          : null,
  };
}

/** "just now", "4 min ago", "2 h ago", "3 d ago"; null when the time cannot be read. */
export function ago(iso: string, now = Date.now()): string | null {
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return null;
  const minutes = Math.max(0, Math.floor((now - then) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  return `${Math.floor(hours / 24)} d ago`;
}

/** "Synced 4 min ago", or that the ticket has not been confirmed yet. */
export function freshness(source: ExternalSource, now = Date.now()): string {
  if (!source.last_refreshed_at) return "Not synced yet";
  return `Synced ${ago(source.last_refreshed_at, now) ?? source.last_refreshed_at}`;
}

/** Whether the source cannot be read, and what to say about it. Never implies completion. */
export function unavailableNotice(
  source: ExternalSource,
  now = Date.now(),
): { title: string; detail: string; since: string; canRetry?: false } | null {
  const unavailable = source.unavailable;
  if (!unavailable || source.ownership !== "external") return null;
  const name = source.provider_name;
  const since = ago(unavailable.since, now) ?? unavailable.since;
  const connectionTitle = connectionUnavailableText(source);
  if (connectionTitle) {
    return {
      title: connectionTitle,
      detail:
        unavailable.code === "connection_removed"
          ? "The last synced copy and your local work are still here. Sync resumes when a connection discovers this issue again."
          : "You’re viewing the last synced copy. Add a connection for this issue in Settings › Ticket sources to refresh it.",
      since: `Since ${since}`,
      canRetry: false,
    };
  }
  // Worded by what failed, once: the provider's own text is not chained on.
  const cause =
    unavailable.code === "not_found"
      ? `${name} says ${source.display} was deleted or is not visible to your account`
      : unavailable.code === "unauthenticated"
        ? `${name} rejected the sign-in, so ${source.display} could not be refreshed`
        : unavailable.code === "forbidden"
          ? `${name} refused access to ${source.display}`
          : `${name} could not be reached for ${source.display}`;
  return {
    title: "Source unavailable",
    // The description card and this notice keep the last synced copy readable.
    detail: `${cause}, and nothing in ticketd was deleted or completed.`,
    since: `Since ${since}`,
  };
}

/**
 * How a closed duplicate's canonical target reads. An external-only target is
 * never presented as a local ticket; one that resolved names the local ticket
 * beside the source's own reference.
 */
export function duplicateTargetParts(target: DuplicateTarget): {
  /** What the target is called. */
  label: string;
  /** The local ticket it resolved to, which can be opened. */
  ticket: string | null;
  note: string;
  /** Where the canonical issue can be opened at its source. */
  url: string | null;
} {
  if (target.kind === "unknown")
    return {
      label: "Unknown",
      ticket: null,
      note: "The source did not name an accessible original.",
      url: null,
    };
  const url = target.url ?? null;
  // A target the source stopped supplying is the last one it named.
  const last = target.last_known
    ? " Last known; the source no longer names it."
    : "";
  if (target.problem === "cycle")
    return {
      label: target.display,
      ticket: null,
      note: "Not followed: it leads back to this ticket." + last,
      url,
    };
  if (target.ticket)
    return {
      label: target.ticket,
      ticket: target.ticket,
      note: target.display + (last ? " ·" + last : ""),
      url,
    };
  return {
    label: target.display,
    ticket: null,
    note: "Not imported into ticketd." + last,
    url,
  };
}

/**
 * The canonical issue a source named for a Duplicate that has no local original:
 * the one rule every surface (row, rail, relationships) follows. A taken-over
 * duplicate keeps the last one as provenance, so ownership is not part of it.
 */
export function externalDuplicateTarget(
  ticket: BrowseTicket,
): DuplicateTarget | null {
  return ticket.status === "Duplicate" && !ticket.duplicate_of
    ? (ticket.source?.duplicate_target ?? null)
    : null;
}

/** What a closed duplicate says about its canonical issue, never inventing one. */
export function duplicateTargetText(target: DuplicateTarget): string {
  if (target.kind === "unknown")
    return "Duplicate; the source did not name an accessible original";
  if (target.problem === "cycle")
    return `Duplicate of ${target.display}; not followed because it leads back to this ticket`;
  return target.ticket
    ? `Duplicate of ${target.ticket} (${target.display})`
    : `Duplicate of ${target.display}`;
}
