import type { Ticket } from "@/lib/api/client";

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
    const page = await invoke("find_tickets_with_updates", args);
    return Array.isArray(page)
      ? (
          page as {
            ticket: Ticket;
            latest_update: Ticket["progress_summary"];
          }[]
        ).map(({ ticket, latest_update }) =>
          compactFixture(ticket, latest_update),
        )
      : page;
  };
}
