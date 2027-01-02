import { useState, type ReactNode } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { StatusMoves } from "@/lib/api/workflow-contract";
import { useWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";
import { StatusMappingRows } from "./StatusMappingRows";
import { selectedStatusMoves } from "./status-moves";
import {
  TicketMoveContext,
  useTicketMoveController,
} from "./ticket-move-controller";

export function TicketMoveProvider({ children }: { children: ReactNode }) {
  const controller = useTicketMoveController();
  return (
    <TicketMoveContext.Provider value={controller.submit}>
      {children}
      <TicketMoveReview controller={controller} />
    </TicketMoveContext.Provider>
  );
}

export function TicketMoveReview({
  controller,
}: {
  controller: ReturnType<typeof useTicketMoveController>;
}) {
  const review = controller.review;
  return review ? (
    <TicketMoveDialog
      key={review.answer.basis}
      review={review}
      controller={controller}
    />
  ) : null;
}

function TicketMoveDialog({
  controller,
  review,
}: {
  controller: ReturnType<typeof useTicketMoveController>;
  review: NonNullable<ReturnType<typeof useTicketMoveController>["review"]>;
}) {
  const workflows = useWorkflowSetup().value?.workflows;
  const [moves, setMoves] = useState<StatusMoves>({});
  const nameOf = (id: string) =>
    workflows?.find((workflow) => workflow.id === id)?.name;
  const [first, ...rest] = review.answer.mappings;
  const shared =
    first && rest.every((row) => row.workflow_id === first.workflow_id)
      ? nameOf(first.workflow_id)
      : undefined;
  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) controller.cancel();
      }}
      title={review.move.title}
      size="sm"
      description={
        shared
          ? `Where each ticket goes in ${shared}`
          : "Choose the new status for each group of tickets."
      }
      primaryLabel={review.move.label}
      blockedReason={null}
      busy={controller.busy}
      preventDismiss={controller.busy}
      onSubmit={() =>
        void controller.apply(
          selectedStatusMoves(review.answer.mappings, moves),
        )
      }
      error={
        controller.failure && <FailureAlert failure={controller.failure} />
      }
    >
      <StatusMappingRows
        mappings={review.answer.mappings}
        moves={moves}
        onChange={(key, status) =>
          setMoves((previous) => ({ ...previous, [key]: status }))
        }
        workflowName={nameOf}
        sharedDestination={!!shared}
      />
    </DialogShell>
  );
}
