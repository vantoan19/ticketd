import type {
  BrowseTicket,
  Project,
  ProjectStatusColumn,
} from "@/lib/api/client";
import {
  namedStatus,
  statusChoices,
  statusColumnsFor,
  type BoardColumnSpec,
} from "./board-columns";
import { ticketStatusChoices } from "./ticket-source";
import type { BulkEdit } from "./useBulkEdit";

/**
 * Named statuses for tickets using one catalog. Across catalogs a kind uses
 * each ticket's default for that kind.
 */
export function bulkStatusOptions(
  selected: readonly Pick<
    BrowseTicket,
    "reference" | "status" | "project_status" | "project_id" | "source"
  >[],
  count: number,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[],
) {
  const [first] = selected;
  const sharing = new Set(
    projects
      .filter(({ status_source }) => status_source === "workspace")
      .map(({ id }) => id),
  );
  const scope = (id: string | null) =>
    id !== null && sharing.has(id) ? null : id;
  const firstScope = scope(first?.project_id ?? null);
  const shared =
    first &&
    selected.length === count &&
    selected.every((ticket) => scope(ticket.project_id) === firstScope)
      ? statusColumnsFor(firstScope, projects, workspaceStatuses)
      : undefined;
  const allowedKinds = selected.map(ticketStatusChoices);
  const choices =
    selected.length < count
      ? []
      : statusChoices(shared).filter(
          (choice) =>
            choice.id !== "Duplicate" &&
            allowedKinds.every((allowed) => allowed.includes(choice.kind)),
        );
  return {
    choices,
    /** How many selected tickets have it. */
    having: (choice: BoardColumnSpec) =>
      selected.filter(
        (ticket) =>
          (shared?.length
            ? (ticket.project_status?.id ?? ticket.status)
            : ticket.status) === choice.id,
      ).length,
    /** What a choice writes beside its kind. */
    write(
      choice: BoardColumnSpec,
    ): [own?: Parameters<BulkEdit["applyStatus"]>[2]] {
      const own = namedStatus(choice);
      const expected = selected.flatMap((ticket) =>
        ticket.project_status
          ? [[ticket.reference, ticket.project_status.id]]
          : [],
      );
      return own || expected.length
        ? [
            {
              ...(own && { projectStatus: own.id }),
              ...(expected.length && {
                expected: Object.fromEntries(expected) as Record<
                  string,
                  string
                >,
              }),
            },
          ]
        : [];
    },
  };
}
