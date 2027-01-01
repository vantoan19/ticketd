import type {
  BrowseTicket,
  Project,
  ProjectStatusColumn,
} from "@/lib/api/client";
import {
  namedStatus,
  statusChoices,
  type BoardColumnSpec,
} from "./board-columns";
import {
  NEEDS_INFO_STATUS_ID,
  type Workflow,
} from "@/lib/api/workflow-contract";
import { ticketStatusChoices, ticketWorkflowColumns } from "./ticket-source";
import type { BulkEdit } from "./useBulkEdit";

/**
 * Named statuses for tickets using one catalog. Across catalogs a kind uses
 * each ticket's default for that kind.
 */
export function bulkStatusOptions(
  selected: readonly Pick<
    BrowseTicket,
    | "reference"
    | "status"
    | "project_status"
    | "project_id"
    | "source"
    | "place"
  >[],
  count: number,
  projects: readonly Project[],
  workspaceStatuses: readonly ProjectStatusColumn[],
  workflows?: readonly Workflow[],
) {
  const catalogs = selected.map((ticket) =>
    ticketWorkflowColumns(ticket, projects, workspaceStatuses, workflows),
  );
  const [first] = catalogs;
  const shared =
    first &&
    selected.length === count &&
    catalogs.every(
      (catalog) =>
        catalog === first ||
        (catalog?.length === first.length &&
          first.every(({ id }, index) => catalog[index]?.id === id)),
    )
      ? first
      : undefined;
  const allowedKinds = selected.map((ticket) =>
    ticketStatusChoices(ticket).filter(
      (kind) =>
        ticket.project_status?.id !== NEEDS_INFO_STATUS_ID ||
        kind === "Canceled",
    ),
  );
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
