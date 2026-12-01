import type { TicketTagGroupFilter } from "@/lib/api/client";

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
    family: string;
    source: string;
  };
  selected: string | null;
  /** The open ticket takes the full width rather than sitting beside the list. */
  expanded: boolean;
  scroll: number;
  /** A Plan scope: the view it is on. */
  planView?: PlanViewMode;
}

/** A Plan's view: its Overview, its List or Board, or its Flow. */
export type PlanViewMode = "overview" | "tickets" | "dependencies";

/** What the Inbox shows when you leave it: the entry selected, by its triage id. */
export interface InboxPlace {
  selected: string | null;
}
