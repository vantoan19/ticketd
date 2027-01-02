import { memo } from "react";
import { m } from "motion/react";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import "@/features/tickets/status-glyph.css";
import { client, type BrowseTicket, type FindFilter } from "@/lib/api/client";
import { spring } from "@/lib/motion-tokens";
import { read, skip } from "@/lib/workspace-reads";
import { useRead } from "@/lib/workspace-reads/use-read";
import type { Step } from "./steps";

/** How many of a step's tickets show under it. */
const SHOWN = 6;
const EMPTY_TICKETS: readonly BrowseTicket[] = [];

const statusColumnPreviewRead = read({
  key: "workflow-status-preview",
  call: ({ filter }: { name: string; filter: FindFilter }) =>
    client.findTicketRowPage(filter).then((page) => page.rows),
  failure: ({ name }) => `load ${name} tickets`,
});

/** A step's first tickets, read with a small preview limit. */
export const WorkflowColumn = memo(function WorkflowColumn({
  project,
  projectNameById,
  step,
  arriving,
  gone,
  glide,
  accessible = false,
}: {
  project: string | null;
  projectNameById: ReadonlyMap<string, string>;
  step: Step | null;
  /** A status about to be deleted whose tickets would come here. */
  arriving: Step | null;
  /** This status is about to be deleted: its tickets show where they would go. */
  gone: boolean;
  glide: number;
  accessible?: boolean;
}) {
  const own = useColumnTickets(project, step);
  const coming = useColumnTickets(project, arriving);
  const rows = gone
    ? []
    : [
        ...own.map((ticket) => ({ ticket, moving: false })),
        ...coming.map((ticket) => ({ ticket, moving: true })),
      ];
  const total = gone ? 0 : (step?.tickets ?? 0) + (arriving?.tickets ?? 0);
  return (
    <div className="wf-column" aria-hidden={!accessible || undefined}>
      {rows.slice(0, SHOWN).map(({ ticket, moving }) => (
        <m.div
          key={ticket.reference}
          layoutId={`wf-${ticket.reference}`}
          layoutDependency={`${moving}${glide}`}
          transition={spring("glide")}
          className="wf-ticket"
          data-moving={moving || undefined}
        >
          <span>
            <StatusIcon
              status={(step ?? arriving)!.kind}
              size={14}
              decorative
            />
            {ticket.reference}
            {project === null && ticket.project_id && (
              <span className="truncate">
                {projectNameById.get(ticket.project_id)}
              </span>
            )}
          </span>
          {ticket.title}
        </m.div>
      ))}
      {total > SHOWN && <span className="wf-more">{total - SHOWN} more</span>}
    </div>
  );
});

function useColumnTickets(project: string | null, step: Step | null) {
  const board: FindFilter = {
    query: "",
    project,
    unlinked: false,
    plan: null,
    status: null,
    tags: [],
    availability: null,
    family: null,
    order: "Workflow",
    limit: SHOWN,
    offset: 0,
  };
  return (
    useRead(
      statusColumnPreviewRead,
      step
        ? {
            name: step.name,
            filter: step.id
              ? { ...board, project_statuses: [step.id] }
              : {
                  ...board,
                  status: step.kind,
                  ...(project === null && { workspace_status_scope: true }),
                },
          }
        : skip,
    ).value ?? EMPTY_TICKETS
  );
}
