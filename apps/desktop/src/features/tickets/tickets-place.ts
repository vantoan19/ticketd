import type { FieldChoice } from "./field-views";
import type { TicketTagGroupFilter, TicketTypeFilter } from "@/lib/api/client";

/**
 * What a ticket scope (All tickets, Ready, In progress, a Project, Trash)
 * shows when you leave it: its filters, its open ticket and how that ticket is
 * open, and the list's scroll. The scope itself is the place's key.
 */
export interface TicketsPlace {
  filters: {
    query: string;
    plan: string;
    status: string;
    availability: string;
    tags: string;
    tagGroups: TicketTagGroupFilter[];
    typeFilter?: TicketTypeFilter | undefined;
    family: string;
    source: string;
    fieldChoices?: FieldChoice[];
  };
  selected: string | null;
  /** The open ticket takes the full width rather than sitting beside the list. */
  expanded: boolean;
  scroll: number;
  /** How many Tickets were loaded at the saved list offset. */
  scrollTicketCount?: number;
  /** How many list pages were loaded so the saved scroll offset stays reachable. */
  pages?: number;
  /** A Plan scope: the view it is on. */
  planView?: PlanViewMode;
  /** A Plan scope: the List or Board it was last given, before the shared default. */
  layout?: TicketLayout;
  /** The Board's scroll: across, and each column's own by status. */
  board?: BoardScroll;
  /** A Plan scope: how far its Overview is scrolled. */
  overview?: number;
  /** A Plan scope: its Flow's selected card and scroll position. */
  flow?: FlowPlace;
  /** How far the open ticket is read down, for the ticket in `selected`. */
  reading?: number;
}

export type TicketLayout = "list" | "board";
export interface BoardScroll {
  left: number;
  columns: Record<string, number>;
  /** Loaded card extent per column (beyond one batch), so saved scroll stays reachable. */
  limits?: Record<string, number>;
}
export interface FlowPlace {
  selected: string | null;
  scroll: number;
  left?: number;
  branch?: { origin: string };
}

/** A Plan's view: its Overview, its List or Board, or its Flow. */
export type PlanViewMode = "overview" | "tickets" | "dependencies";

/** What the Inbox shows when you leave it: the entry selected, by its triage id. */
export interface InboxPlace {
  selected: string | null;
  neighbors?: string[];
}

export type TicketScope = {
  kind: "all" | "ready" | "progress" | "trash";
  project: string;
  plan: string;
  /** Explicitly opened from an archived directory. */
  includeArchived?: boolean;
};

/** A scope's key in the ticket places: scopes differ by kind, Project and Plan. */
export const ticketScopeKey = ({
  kind,
  project,
  plan,
  includeArchived,
}: TicketScope) =>
  `${includeArchived ? "archive/" : ""}${kind}:${project}:${plan}`;

/** All tickets, the scope the app starts in. */
export const ALL_TICKETS = ticketScopeKey({
  kind: "all",
  project: "all",
  plan: "",
});

/** The scope a key names, or null for a key that is not one. */
export function ticketScopeOf(key: string): TicketScope | null {
  const match = /^(archive\/)?(all|ready|progress|trash):([^:]*):(.*)$/.exec(
    key,
  );
  if (!match) return null;
  return {
    kind: match[2] as TicketScope["kind"],
    project: match[3] ?? "all",
    plan: match[4] ?? "",
    ...(match[1] && { includeArchived: true }),
  };
}
