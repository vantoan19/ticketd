import { stepsClient, type StepState } from "@/lib/api/steps";
import type { Ticket } from "@/lib/api/client";
import { useReadMany, type BatchedRead } from "@/lib/workspace-reads";

const stepStateRead: BatchedRead<StepState> = {
  kind: "read",
  key: "step-state",
  limit: 50,
  call: async (references) =>
    new Map(
      (await stepsClient.states(references)).map((state) => [
        state.reference,
        state,
      ]),
    ),
  failure: "load what goes on at this step",
};

/**
 * What goes on at a ticket's step, when an Agent works there and there is
 * something to say. An answer for an earlier visit of the step says nothing.
 */
export function useStepState(
  ticket: Ticket,
  active: boolean,
): StepState | null {
  const visit = ticket.place?.visit?.id;
  const shown =
    active &&
    !ticket.trashed &&
    visit !== undefined &&
    // At a step of whoever has it, an Agent can be started again by the move.
    (ticket.place?.step.who?.kind === "agent" ||
      ticket.place?.step.who?.kind === "holder");
  const states = useReadMany(
    stepStateRead,
    shown ? [ticket.reference] : [],
    shown,
  );
  const state = shown ? states.value(ticket.reference) : undefined;
  return state && state.visit === visit && state.standing.kind !== "open"
    ? state
    : null;
}
