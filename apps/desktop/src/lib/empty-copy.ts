import { plural } from "@/lib/format";

/*
 * Boot-path empty-state words (TicketListPane). Lazy views read their empty
 * states from `lib/empty-copy-views.ts` so view copy stays out of `app-lib`.
 */
const BOOT_COPY = {
  "tickets-first-run": {
    title: "No tickets yet",
    sentence: "Tickets you create or import appear here.",
    action: "New ticket",
  },
  "tickets-ready": {
    title: "No Ready tickets",
    sentence: "Todo tickets appear here once nothing blocks them.",
  },
  "tickets-progress": {
    title: "Nothing in progress",
    sentence: "Move a ticket to In progress when work starts.",
  },
  "tickets-no-project": {
    title: "No tickets without a project",
    sentence: "Every ticket belongs to a project.",
  },
  "tickets-project-archived": {
    title: "No tickets in {name}",
    sentence:
      "It's archived. Tickets that belong to it keep the link, including tickets in Trash.",
  },
  "tickets-project": {
    title: "No tickets in {name}",
    sentence: "Tickets you create in this project appear here.",
    action: "New ticket",
  },
  "tickets-trash": {
    title: "Trash is empty",
    sentence: "Tickets you move to Trash wait here.",
  },
  "tickets-search": {
    title: "No tickets match “{query}”",
    sentence: "Searched titles, descriptions and updates in {name}.",
  },
  "tickets-search-filtered": {
    title: "No tickets match “{query}”",
    sentence:
      "Searched titles, descriptions and updates in {name} with {filters} applied.",
  },
  "tickets-filters": {
    title: "No tickets match these filters",
    sentence: "Remove a filter above to see more tickets.",
  },
  "plan-empty": {
    title: "No tickets in {name}",
    sentence: "Add existing tickets or create one.",
    action: "Add to Plan…",
  },
  "plan-archived": {
    title: "No tickets in this Plan",
    sentence: "Reactivate the Plan to add tickets.",
  },
} satisfies Record<string, EmptyCopy>;

export type EmptyCopy = { title: string; sentence: string; action?: string };
export type BootEmptyView = keyof typeof BOOT_COPY;

export function formatEmptyCopy(
  copy: EmptyCopy,
  values: { query?: string; name?: string; filters?: number } = {},
): EmptyCopy {
  const fill = (text: string) =>
    text
      .replaceAll("{query}", values.query ?? "")
      .replaceAll("{name}", values.name ?? "")
      .replaceAll("{filters}", plural(values.filters ?? 0, "filter"));
  return {
    title: fill(copy.title),
    sentence: fill(copy.sentence),
    ...(copy.action && { action: copy.action }),
  };
}

/** The words for an empty boot view, with its placeholders filled. */
export function emptyCopy(
  view: BootEmptyView,
  values: { query?: string; name?: string; filters?: number } = {},
): EmptyCopy {
  return formatEmptyCopy(BOOT_COPY[view], values);
}
