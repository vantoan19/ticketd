import {
  client,
  type BrowseTicket,
  type FindFilter,
  type Ticket,
} from "@/lib/api/client";
import { getGithubRepositories } from "@/lib/api/github";
import { sourcesClient } from "@/lib/api/sources";
import { progressSummary } from "./ticket-row";
import { pagedRead, read } from "@/lib/workspace-reads";

export const PAGE_SIZE = 50;

export const sourceCatalogRead = read({
  key: "source-catalog",
  call: sourcesClient.list,
  failure: "load ticket sources",
});

export const githubRepositoriesRead = read({
  key: "github-repositories",
  call: getGithubRepositories,
  failure: "load GitHub settings",
});

export const heldAgentFilterChoicesRead = read({
  key: "held-agent-filter-choices",
  call: (ids: string[]) => client.heldAgentFilterChoices(ids),
  failure: "load retained Agent filters",
});

export const projectsRead = read({
  key: "projects",
  call: () => client.listProjects(),
  failure: "load Projects",
});

export const plansRead = read({
  key: "plans",
  call: () => client.listPlans(),
  failure: "load Plans",
});

export type TicketListArgs =
  { trash: true } | { trash: false; filter: FindFilter };

type TicketPage = {
  rows: BrowseTicket[];
  nextOffset: number | null;
};

/** The page with `updated` over its row of the same id; the same page if none. */
function withTicket(page: TicketPage, updated: Ticket): TicketPage {
  let changed = false;
  const rows = page.rows.map((item) => {
    if (item.id !== updated.id) return item;
    changed = true;
    return mergeTicketPreservingSummary(item, updated);
  });
  return changed ? { ...page, rows } : page;
}

type TicketListValue = {
  tickets: BrowseTicket[];
  pageCount: number;
};

function joinTicketPages(pages: readonly TicketPage[]): TicketListValue {
  return {
    tickets: [
      ...new Map(
        pages.flatMap(({ rows }) => rows).map((ticket) => [ticket.id, ticket]),
      ).values(),
    ],
    pageCount: pages.length,
  };
}

export const ticketListRead = pagedRead<
  TicketListArgs,
  TicketPage,
  TicketListValue
>({
  key: "ticket-list",
  call: async (args, offset) => {
    if (args.trash) {
      const rows = await client.listTrash();
      return { rows, nextOffset: null };
    }
    const rows = await client.findTicketRows({
      ...args.filter,
      offset,
      limit: PAGE_SIZE,
    });
    return {
      rows,
      nextOffset: rows.length === PAGE_SIZE ? offset + PAGE_SIZE : null,
    };
  },
  next: (page) => page.nextOffset,
  join: joinTicketPages,
  // A Ticket a write returned changes its row in place in every cached list.
  seededBy: { ticket: (ticket, page) => withTicket(page, ticket) },
  failure: "load tickets",
  more: "load more tickets",
});

export const statusCountsRead = read({
  key: "ticket-status-counts",
  call: (filter: FindFilter) => client.countTickets(filter),
  failure: "count tickets",
});

export type BoardColumnArgs = {
  /** The column's name, for the failure words. */
  name: string;
  /** The Board's filter narrowed to the column. */
  filter: FindFilter;
  /**
   * The Board's own filter. Part of the read's identity, so a column is read
   * anew when the Board comes to be filtered to what the column already asks.
   */
  board: FindFilter;
};

/** One Board column’s card pages, with the same progress as List rows. */
export const boardColumnCardsRead = pagedRead<
  BoardColumnArgs,
  TicketPage,
  TicketListValue
>({
  key: "board-column-cards",
  call: async ({ filter }, offset) => {
    const page = await client.findTicketRowPage({
      ...filter,
      offset,
      limit: PAGE_SIZE,
    });
    return { rows: page.rows, nextOffset: page.next_offset };
  },
  next: (page) => page.nextOffset,
  join: joinTicketPages,
  failure: ({ name }) => `load ${name} tickets`,
  more: ({ name }) => `load more ${name} tickets`,
});

export const sourceCountsRead = read({
  key: "ticket-source-counts",
  call: (filter: FindFilter) => client.countBySource(filter),
  failure: "count tickets by source",
});

export const sourceHealthRead = read({
  key: "source-health",
  call: sourcesClient.health,
  failure: "check sync health",
});

/**
 * Use the returned Ticket's eligible progress when available. Write results
 * without a summary can retain the existing brief when its Activity ID agrees.
 */
export function mergeTicketPreservingSummary(
  existing: BrowseTicket,
  updated: Ticket,
): Ticket {
  if (progressSummary(updated) !== undefined) return updated;
  const summary = progressSummary(existing);
  return summary !== undefined &&
    summary?.activity_id === updated.latest_update?.activity_id
    ? { ...updated, progress_summary: summary }
    : updated;
}
