import { useContext } from "react";
import { PlanNavigation } from "@/features/documents/navigation";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import type { RecordClickOptions } from "@/features/tabs/record-tab-navigation";
import { LinkedWork, LinkedWorkDialogs } from "./LinkedWork";
import { useOpenTicket } from "./open-ticket";
import { TicketContextLine } from "./TicketContextLine";
import { useLinkedWork } from "./useLinkedWork";
import "./properties.css";

/**
 * A ticket's Details (inline column, or a docked popover when the main column
 * would drop below 480px): the property card (Status, Project, Plan, Chats,
 * Tags, Add property) and the Linked rail, as the ticket page's rail shows them.
 */
export function TicketDetailsSidebar({
  projects,
  plans,
  select,
  onNavigate,
}: {
  projects: Project[];
  plans: Plan[];
  select: (reference: string, options?: RecordClickOptions) => void;
  /** Called after navigating from a docked popover so it closes cleanly. */
  onNavigate?: (() => void) | undefined;
}) {
  const { record: ticket } = useOpenTicket();
  const work = useLinkedWork();
  const planNavigation = useContext(PlanNavigation);
  const open = (reference: string, options?: RecordClickOptions) => {
    onNavigate?.();
    select(reference, options);
  };
  const openPlan =
    planNavigation &&
    ((planId: string, options?: RecordClickOptions) => {
      onNavigate?.();
      planNavigation(planId, options);
    });
  return (
    <div
      className="main-details-scroll ticket-detail-rail"
      data-ticket-details-body=""
    >
      {!ticket.trashed && <LinkedWorkDialogs work={work} />}
      <LinkedWork
        work={work}
        select={open}
        onMention={(target) => open(target.reference)}
        railLead={(subtickets) => (
          <TicketContextLine
            rail
            projects={projects}
            plans={plans}
            work={work}
            select={open}
            subtickets={subtickets}
            openPlan={openPlan ?? undefined}
            onOpenSubtickets={() => undefined}
          />
        )}
      />
    </div>
  );
}
