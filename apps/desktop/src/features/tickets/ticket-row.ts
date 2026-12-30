import { externalDuplicateTarget } from "./ticket-source";
import type { BrowseTicket, Ticket } from "@/lib/api/client";

export function isFullTicket(ticket: BrowseTicket): ticket is Ticket {
  return "body" in ticket;
}

export type RowScope = {
  /** Show the Plan when the view spans several Plans. */
  showPlan: boolean;
  /** Show the project when the view spans several projects. */
  showProject: boolean;
  plans: { id: string; name: string }[];
  projects: { id: string; name: string }[];
  planById?: ReadonlyMap<string, string>;
  projectById?: ReadonlyMap<string, string>;
};

export type Readiness =
  | { kind: "ready" }
  | { kind: "blocked"; by: string; more: number; trashed?: boolean }
  | { kind: "status"; status: string };

/** Ready and Blocked apply only to Todo; every other status shows its word. */
export function readiness(ticket: BrowseTicket): Readiness {
  if (ticket.status !== "Todo" || !ticket.availability)
    return { kind: "status", status: ticket.status };
  if (ticket.availability === "Ready") return { kind: "ready" };
  let first: { reference: string; trashed: boolean } | null | undefined;
  let count: number;
  if (isFullTicket(ticket)) {
    const blockers = ticket.prerequisites.filter((item) => item.unresolved);
    first = blockers[0];
    count = blockers.length;
  } else {
    first = ticket.first_unresolved;
    count = ticket.prerequisites.unresolved;
  }
  if (!first) return { kind: "status", status: ticket.status };
  return {
    kind: "blocked",
    by: first.reference,
    more: count - 1,
    ...(first.trashed ? { trashed: true } : {}),
  };
}

export function readinessLabel(value: Readiness) {
  if (value.kind === "ready") return "Ready";
  if (value.kind === "status") return value.status;
  return `Blocked by ${value.by}${value.trashed ? " (in Trash)" : ""}${value.more > 0 ? ` and ${value.more} more` : ""}`;
}

export function readyForReview(ticket: BrowseTicket): boolean {
  const agent = progressSummary(ticket)?.editing_agent;
  return (
    ticket.status === "In review" && Boolean(agent) && agent !== "local-person"
  );
}

export function progressSummary(ticket: BrowseTicket) {
  return isFullTicket(ticket) ? ticket.progress_summary : ticket.latest_update;
}

/** A card or row has no room for names: several blockers read as one count. */
export function blockedLabel(value: Readiness) {
  return value.kind === "blocked" && value.more > 0
    ? `Blocked by ${value.more + 1} tickets`
    : readinessLabel(value);
}

/** Visible form: the count comes right after the first blocker so truncation cannot hide it. */
export function readinessShortLabel(value: Readiness) {
  if (value.kind !== "blocked" || value.more === 0)
    return readinessLabel(value);
  return `Blocked by ${value.by}${value.trashed ? " (in Trash)" : ""} +${value.more}`;
}

export type RowContextKind = "duplicate" | "subticket" | "plan" | "project";

/** At most one context item: duplicate, parent, Plan, then project. */
export function rowContextItem(
  ticket: BrowseTicket,
  scope: RowScope,
  includeDuplicate = true,
): { kind: RowContextKind; label: string } | null {
  if (includeDuplicate && ticket.duplicate_of)
    return { kind: "duplicate", label: `Duplicate of ${ticket.duplicate_of}` };
  // An externally closed duplicate names the source's canonical issue, or says it is unknown.
  const target = externalDuplicateTarget(ticket);
  if (includeDuplicate && target)
    return {
      kind: "duplicate",
      label:
        target.kind === "external"
          ? `Duplicate of ${target.ticket ?? target.display}`
          : "Duplicate · target unknown",
    };
  if (ticket.parent)
    return {
      kind: "subticket",
      label: `Subticket of ${ticket.parent.reference}${ticket.parent.trashed ? " (trashed)" : ""}`,
    };
  const planName =
    scope.showPlan && ticket.plan_id
      ? scope.planById
        ? scope.planById.get(ticket.plan_id)
        : scope.plans.find((item) => item.id === ticket.plan_id)?.name
      : undefined;
  if (planName) return { kind: "plan", label: planName };
  const projectName =
    scope.showProject && ticket.project_id
      ? scope.projectById
        ? scope.projectById.get(ticket.project_id)
        : scope.projects.find((item) => item.id === ticket.project_id)?.name
      : undefined;
  return projectName ? { kind: "project", label: projectName } : null;
}

/** Fit whole pills, reserving the actual count width whenever tags remain. */
export function fittingTags(
  widths: readonly number[],
  room: number,
  countWidth: (hidden: number) => number,
): number {
  const gap = 4;
  let used = 0;
  let fit = 0;
  for (const [index, width] of widths.entries()) {
    used += width + (index ? gap : 0);
    if (used > room) break;
    const hidden = widths.length - index - 1;
    if (hidden === 0 || used + gap + countWidth(hidden) <= room)
      fit = index + 1;
  }
  return fit;
}
