import { useState, type ReactElement } from "react";
import { TicketContextTarget } from "@/features/tickets/TicketContextTarget";
import { useTicket } from "@/features/tickets/open-ticket";
import type { PlanChoice } from "@/features/tickets/ticket-actions-support";
import type { Project, Ticket } from "@/lib/api/client";
import type { View } from "@/lib/api/plans";

type Member = View["members"][number];

/**
 * What the Overview knows of a member until its Ticket is read: enough for the
 * menu's rows to draw. Tags and the source arrive with the read, which starts
 * when the menu first opens.
 */
function asTicket(member: Member, planId: string): Ticket {
  return {
    id: member.id ?? "",
    trashed: false,
    reference: member.reference,
    title: member.title,
    status: member.status,
    body: "",
    updated_at: member.updated_at,
    latest_update: member.latest_update,
    tags: [],
    project_id: member.project_id,
    plan_id: planId,
    availability: member.availability,
    parent: member.parent,
    children: member.children,
    duplicate_of: null,
    source: null,
    prerequisites: member.prerequisites,
  };
}

/**
 * A Plan member's Overview row with the ticket right-click menu the ticket
 * list uses: single-ticket only, the Overview has no checkboxes.
 */
export function PlanTicketMenu({
  member,
  planId,
  projects,
  plans,
  open,
  onOpen,
  children,
}: {
  member: Member;
  planId: string;
  projects: readonly Project[];
  plans: readonly PlanChoice[];
  /** The ticket is open beside the Overview. */
  open: boolean;
  onOpen: () => void;
  children: ReactElement;
}) {
  const [opened, setOpened] = useState(false);
  const read = useTicket(opened ? member.reference : null).value;
  return (
    <TicketContextTarget
      ticket={read ?? asTicket(member, planId)}
      projects={[...projects]}
      plans={[...plans]}
      open={open}
      onOpen={onOpen}
      onOpenChange={(next) => next && setOpened(true)}
    >
      {children}
    </TicketContextTarget>
  );
}
