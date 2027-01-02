import { g } from "@/lib/wire-guard";
import { invoke } from "./bridge-failure";
import { ticketSchema, type DependencyDecision, type Ticket } from "./client";
import { reviewDeliverySchema } from "./client-lazy";
import { lazySchema } from "./lazy-schema";

const decisionSchema = lazySchema(() =>
  g.object({
    ticket: ticketSchema,
    decision_id: g.string(),
    delivery: reviewDeliverySchema.nullish(),
  }),
);

export type StepDecision = {
  visit: string;
  outcome: string | null;
  basis: string;
};

export type DuplicateDecision = {
  canonical: string;
  expected_canonical: string;
  decisions: DependencyDecision[];
};

export type SubmitDuplicateOutcome = (
  decision: DuplicateDecision,
  requestId: string,
) => Promise<Ticket>;

export const outcomeDecisions = {
  async decide(
    reference: string,
    decision: StepDecision,
    requestId: string,
    words?: string,
    duplicate?: DuplicateDecision,
  ) {
    return decisionSchema.parse(
      await invoke("decide_step", {
        reference,
        ...decision,
        requestId,
        ...(words !== undefined && { words }),
        ...(duplicate !== undefined && { duplicate }),
      }),
    );
  },
  async undo(reference: string, decided: string, requestId: string) {
    return ticketSchema.parse(
      await invoke("undo_decide_step", { reference, decided, requestId }),
    );
  },
};
