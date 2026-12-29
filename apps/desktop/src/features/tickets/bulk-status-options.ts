import type { BrowseTicket, Project } from "@/lib/api/client";
import {
  namedStatus,
  statusChoices,
  type BoardColumnSpec,
} from "./board-columns";
import type { BulkEdit } from "./useBulkEdit";

/**
 * The statuses several tickets can be given: their shared Project's own, else
 * the kinds, where a kind means each Project's default.
 */
export function bulkStatusOptions(
  selected: readonly Pick<
    BrowseTicket,
    "reference" | "status" | "project_status" | "project_id"
  >[],
  count: number,
  projects: readonly Project[],
) {
  const [first] = selected;
  const shared =
    selected.length === count &&
    selected.every((ticket) => ticket.project_id === first?.project_id)
      ? projects.find((project) => project.id === first?.project_id)?.statuses
      : undefined;
  const choices = statusChoices(shared).filter(
    (choice) => choice.id !== "Duplicate",
  );
  return {
    choices,
    /** How many selected tickets have it. */
    having: (choice: BoardColumnSpec) =>
      selected.filter(
        (ticket) =>
          (shared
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
