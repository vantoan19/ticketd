import type { Ticket } from "@/lib/api/client";
import type { StepDecision } from "@/lib/api/outcome-decisions";
import { NEEDS_INFO_STATUS_ID, type Way } from "@/lib/api/workflow-contract";

export function waitsForInfo(ticket: Ticket) {
  return !ticket.trashed && ticket.place?.step.id === NEEDS_INFO_STATUS_ID;
}

export function showsDecisionCardInPlan(ticket: Ticket, hasDecision: boolean) {
  const result = ticket.place?.last_decision?.kind;
  return (
    !ticket.trashed &&
    (ticket.status === "In review" ||
      waitsForInfo(ticket) ||
      hasDecision ||
      result === "change_requested" ||
      result === "answered")
  );
}

export function usesReviewOutcomes(ticket: Ticket) {
  return ticket.status === "In review" && !!ticket.place?.step.outcomes?.length;
}

export function workflowDecision(
  ticket: Pick<Ticket, "place">,
  way: Way | undefined,
): StepDecision | undefined {
  const visit = ticket.place?.visit?.id;
  const basis = way?.basis ?? ticket.place?.decision_basis;
  return visit && basis
    ? { visit, outcome: way?.outcome ?? null, basis }
    : undefined;
}

export function reviewOutcomes(ticket: Ticket) {
  const ways = ticket.place?.ways ?? [];
  return {
    onward: ways.find(
      ({ way, to }) => way === "on" || (way === "end" && to.kind === "Done"),
    ),
    back: ways.find(({ way }) => way === "back"),
  };
}
