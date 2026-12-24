import { useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Reference } from "@/components/ui/reference";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { DocumentSummary } from "./api";

/** How many records the side rail lists before "Show n more". */
const RAIL_LIMIT = 6;
const finished = ["Done", "Canceled", "Duplicate"];

/**
 * What a Document belongs to: its Plans (Archived ones included, each with the Document's role in
 * it) and its tickets with their status. The same list serves the end of a Document and, later,
 * a side rail; it says nothing when there is nothing to list.
 */
export function LinkedItems({
  plans,
  tickets,
  onOpenPlan,
  onOpenTicket,
  limited = false,
}: {
  plans: NonNullable<DocumentSummary["plans"]>;
  tickets: NonNullable<DocumentSummary["tickets"]>;
  onOpenPlan?: ((id: string) => void) | undefined;
  onOpenTicket?: ((reference: string) => void) | undefined;
  /** Only the first few, open tickets first: the rail shares its room with the outline. */
  limited?: boolean;
}) {
  const [all, setAll] = useState(false);
  if (plans.length + tickets.length === 0) return null;
  const ordered = limited
    ? [...tickets].sort(
        (a, b) =>
          Number(finished.includes(a.status)) -
          Number(finished.includes(b.status)),
      )
    : tickets;
  const cut = limited && !all;
  const listedPlans = cut ? plans.slice(0, RAIL_LIMIT) : plans;
  const listed = cut
    ? ordered.slice(0, RAIL_LIMIT - listedPlans.length)
    : ordered;
  const hidden =
    plans.length + ordered.length - listedPlans.length - listed.length;
  return (
    <>
      <ul className="document-linked-items">
        {listedPlans.map((plan) => (
          <li key={plan.id}>
            <Button variant="ghost" onClick={() => onOpenPlan?.(plan.id)}>
              <DesktopIcon name="Layers" size={14} />
              <span className="connected-label">
                {plan.name}
                <span className="document-linked-role">
                  {" "}
                  · {plan.spec ? "spec" : "supporting"}
                  {plan.archived && " · archived"}
                </span>
              </span>
            </Button>
          </li>
        ))}
        {listed.map((ticket) => (
          <li key={ticket.reference}>
            <Button
              variant="ghost"
              onClick={() => onOpenTicket?.(ticket.reference)}
            >
              <StatusIcon status={ticket.status} />
              <span className="connected-label">
                <Reference>{ticket.reference}</Reference> {ticket.title}
              </span>
            </Button>
          </li>
        ))}
      </ul>
      {hidden > 0 && (
        <div className="document-linked-more">
          <Button variant="ghost" onClick={() => setAll(true)}>
            Show {hidden} more
          </Button>
        </div>
      )}
    </>
  );
}
