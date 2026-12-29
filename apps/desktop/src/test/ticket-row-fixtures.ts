import type { FindFilter, Ticket } from "@/lib/api/client";

/** Project a full Ticket fixture to the wire values of a browse row. */
export function compactFixture(
  ticket: Ticket,
  latest = ticket.progress_summary ?? null,
) {
  const {
    id,
    local_number,
    reference,
    title,
    status,
    trashed,
    project_id,
    plan_id,
    updated_at,
    availability,
    tags,
    source,
    parent,
    duplicate_of,
    prerequisites,
  } = ticket;
  const unresolved = (prerequisites ?? []).filter(
    (blocker) => blocker.unresolved,
  );
  return {
    id,
    local_number: local_number ?? 1,
    reference,
    title,
    status,
    trashed,
    project_id,
    plan_id,
    updated_at,
    availability,
    tags,
    parent,
    duplicate_of: duplicate_of ?? null,
    latest_update: latest,
    source: source
      ? {
          ...source,
          place_label: source.place_label ?? "",
          unavailable: Boolean(source.unavailable),
        }
      : null,
    prerequisites: {
      total: (prerequisites ?? []).length,
      unresolved: unresolved.length,
    },
    first_unresolved: unresolved[0] ?? null,
    publication_pending: Boolean(ticket.publication),
    ...(ticket.fields && { fields: ticket.fields }),
    ...(ticket.assigned_agent && {
      assigned_agent: ticket.assigned_agent,
    }),
  };
}

/** Let a fixture that drives both views serve the same data in their two wire formats. */
export function withTicketRowFixtures(
  invoke: (command: string, args?: unknown) => unknown,
  directRows = () => false,
) {
  return async (command: string, args?: unknown) => {
    if (command !== "find_ticket_rows" || directRows())
      return invoke(command, args);
    const request = args as { filter: FindFilter; withContinuation?: boolean };
    const { filter } = request;
    // A fixture stands in for the native read, which inspects one extra row
    // without including it in the reply.
    const page = await invoke(
      "find_tickets_with_updates",
      request.withContinuation
        ? { ...request, filter: { ...filter, limit: filter.limit + 1 } }
        : args,
    );
    if (!Array.isArray(page)) return page;
    const entries = page as {
      ticket: Ticket;
      latest_update: Ticket["progress_summary"];
    }[];
    const rows = (
      request.withContinuation ? entries.slice(0, filter.limit) : entries
    ).map(({ ticket, latest_update }) => compactFixture(ticket, latest_update));
    return request.withContinuation
      ? {
          rows,
          next_offset:
            entries.length > filter.limit ? filter.offset + filter.limit : null,
        }
      : rows;
  };
}
