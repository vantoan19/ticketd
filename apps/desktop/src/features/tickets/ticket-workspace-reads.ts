import {
  client,
  type BrowseTicket,
  type FindFilter,
  type Ticket,
} from "@/lib/api/client";
import { getGithubRepositories } from "@/lib/api/github";
import { sourcesClient } from "@/lib/api/sources";
import type { TicketStatus } from "@/lib/statuses";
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

type TicketPage<Row = Ticket> = {
  rows: Row[];
  nextOffset: number | null;
};

/** The page with `updated` over its row of the same id; the same page if none. */
function withTicket(
  page: TicketPage<BrowseTicket>,
  updated: Ticket,
): TicketPage<BrowseTicket> {
  let changed = false;
  const rows = page.rows.map((item) => {
    if (item.id !== updated.id) return item;
    changed = true;
    return mergeTicketPreservingSummary(item, updated);
  });
  return changed ? { ...page, rows } : page;
}

type TicketListValue<Row = Ticket> = {
  tickets: Row[];
  pageCount: number;
};

export const ticketListRead = pagedRead<
  TicketListArgs,
  TicketPage<BrowseTicket>,
  TicketListValue<BrowseTicket>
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
  join: (pages) => ({
    tickets: [
      ...new Map(
        pages.flatMap(({ rows }) => rows).map((ticket) => [ticket.id, ticket]),
      ).values(),
    ],
    pageCount: pages.length,
  }),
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
  status: TicketStatus;
  filter: FindFilter;
};

/**
 * One Board column's card pages. Uses `client.findTickets` (`find_tickets_with_updates`)
 * so latest authored progress (`progress_summary`) stays present on Board cards.
 */
export const boardColumnCardsRead = pagedRead<
  BoardColumnArgs,
  TicketPage,
  TicketListValue
>({
  key: "board-column-cards",
  call: async ({ status, filter }, offset) => {
    const rows = await client.findTickets({
      ...filter,
      status,
      offset,
      limit: PAGE_SIZE,
    });
    return {
      rows,
      nextOffset: rows.length === PAGE_SIZE ? offset + PAGE_SIZE : null,
    };
  },
  next: (page) => page.nextOffset,
  join: (pages) => ({
    tickets: [
      ...new Map(
        pages.flatMap(({ rows }) => rows).map((ticket) => [ticket.id, ticket]),
      ).values(),
    ],
    pageCount: pages.length,
  }),
  failure: ({ status }) => `load ${status} tickets`,
  more: ({ status }) => `load more ${status} tickets`,
});

export const boardColumnCountRead = read({
  key: "board-column-count",
  call: ({ status, filter }: BoardColumnArgs) =>
    client.countTickets({ ...filter, status }),
  failure: ({ status }) => `count ${status} tickets`,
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
 * Use the returned Ticket for immediate row changes. The next list read
 * refreshes progress, which has different eligibility from the full Ticket's
 * latest Activity. A legacy full row can keep its summary when the IDs agree.
 */
export function mergeTicketPreservingSummary(
  existing: BrowseTicket,
  updated: Ticket,
): Ticket {
  const summary =
    "body" in existing ? existing.progress_summary : existing.latest_update;
  return summary !== undefined &&
    (!("body" in existing) ||
      summary?.activity_id === updated.latest_update?.activity_id)
    ? { ...updated, progress_summary: summary }
    : updated;
}
