import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Button } from "@/components/ui/button";
import { Reference } from "@/components/ui/reference";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { DocumentSummary } from "./api";
import { formatCount } from "@/lib/format";

/** How many records a list shows before "Show n more". */
const FIRST_FEW = 6;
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
  // One left over is shown: "Show 1 more" would take the same room.
  const cut = limited && !all && plans.length + tickets.length > FIRST_FEW + 1;
  const listedPlans = cut ? plans.slice(0, FIRST_FEW) : plans;
  const listed = cut
    ? ordered.slice(0, FIRST_FEW - listedPlans.length)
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
            Show {formatCount(hidden)} more
          </Button>
        </div>
      )}
    </>
  );
}

/** The first six of a long list, then "Show n more". */
export function FirstFew<T>({
  items,
  children,
}: {
  items: readonly T[];
  children: (shown: readonly T[]) => ReactNode;
}) {
  const [all, setAll] = useState(false);
  const long = items.length > FIRST_FEW + 1;
  return (
    <>
      {children(long && !all ? items.slice(0, FIRST_FEW) : items)}
      {long && (
        <div className="document-linked-more">
          <Button
            variant="ghost"
            aria-expanded={all}
            onClick={() => setAll(!all)}
          >
            {all
              ? "Show fewer"
              : `Show ${formatCount(items.length - FIRST_FEW)} more`}
          </Button>
        </div>
      )}
    </>
  );
}
