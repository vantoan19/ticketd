import { z } from "zod";
import { invoke, structured } from "./bridge-failure";

const deadlines = z
  .array(z.iso.datetime())
  .transform((values) => values.map(Date.parse));
const attentionSchema = z.array(
  z.object({
    reference: z.string(),
    checks_failed_until: deadlines,
    changes_requested_until: deadlines,
  }),
);

export async function readTicketPullRequestAttention(references: string[]) {
  return attentionSchema.parse(
    await structured(invoke("ticket_pull_request_attention", { references })),
  );
}
