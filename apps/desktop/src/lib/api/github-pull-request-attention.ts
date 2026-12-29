import { g } from "@/lib/wire-guard";
import { invoke, structured } from "./bridge-failure";

const deadlines = g
  .array(g.iso.datetime())
  .transform((values) => values.map(Date.parse));
const attentionSchema = g.array(
  g.object({
    reference: g.string(),
    checks_failed_until: deadlines,
    changes_requested_until: deadlines,
  }),
);

export async function readTicketPullRequestAttention(references: string[]) {
  return attentionSchema.parse(
    await structured(invoke("ticket_pull_request_attention", { references })),
  );
}
