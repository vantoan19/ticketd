import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";

type TagMembership = { id: string; group_id: string | null };
export type TicketTagMoveDestination =
  | { kind: "new_group"; name: string; new_tags: string[] }
  | { kind: "group"; id: string }
  | { kind: "other_tags" };

export type TicketTagMove = {
  destination: TicketTagMoveDestination;
  tags: TagMembership[];
};

const conflictSchema = z.object({
  reference: z.string(),
  title: z.string(),
  trashed: z.boolean(),
  candidates: z.array(z.object({ id: z.string(), name: z.string() })),
});

const previewSchema = z.object({
  basis: z.string(),
  destination_name: z.string(),
  affected_tickets: z.number().int().nonnegative(),
  conflicts: z.array(conflictSchema),
});

const appliedSchema = previewSchema
  .pick({
    destination_name: true,
    affected_tickets: true,
  })
  .extend({ changed_tickets: z.number().int().nonnegative() });

export type TicketTagMoveConflict = z.infer<typeof conflictSchema>;
export type TicketTagMovePreview = z.infer<typeof previewSchema>;
export type AppliedTicketTagMove = z.infer<typeof appliedSchema>;
export type TicketTagMoveChoice = { reference: string; tag_id: string };

export const ticketTagMovesClient = {
  async preview(change: TicketTagMove) {
    return previewSchema.parse(
      await invoke("preview_ticket_tag_move", { change }),
    );
  },
  async apply(
    change: TicketTagMove,
    basis: string,
    choices: TicketTagMoveChoice[],
    requestId: string,
  ) {
    return appliedSchema.parse(
      await invoke("apply_ticket_tag_move", {
        change,
        basis,
        choices,
        requestId,
      }),
    );
  },
  async undo(moveRequestId: string, requestId: string) {
    await invoke("undo_ticket_tag_move", { moveRequestId, requestId });
  },
};
