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

/** A step that an Agent works or that only waits: one that may have something to say. */
export function stepMaySpeak(ticket: Ticket) {
  const who = ticket.place?.step.who?.kind;
  return (
    !ticket.trashed &&
    ticket.place?.visit !== undefined &&
    (who === "agent" || who === "holder" || who === "nobody")
  );
}

/**
 * What goes on at a ticket's step, when an Agent works there or it only waits,
 * and there is something to say. An answer for an earlier visit of the step says nothing.
 */
export function useStepState(
  ticket: Ticket,
  active: boolean,
): StepState | null {
  const visit = ticket.place?.visit?.id;
  const speaks = stepMaySpeak(ticket);
  const states = useReadMany(
    stepStateRead,
    speaks ? [ticket.reference] : [],
    active && speaks,
  );
  // Until its own read answers, what came with the ticket stands. A page that is
  // being left is still seen: without its card it would jump.
  const state = speaks
    ? (states.value(ticket.reference) ?? ticket.step_state)
    : undefined;
  return state && state.visit === visit && state.standing.kind !== "open"
    ? state
    : null;
}
