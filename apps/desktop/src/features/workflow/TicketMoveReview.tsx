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

/** What else the move does, as core answered it. */
function MoveNotes({
  notes,
}: {
  notes: NonNullable<
    ReturnType<typeof useTicketMoveController>["review"]
  >["answer"]["notes"];
}) {
  const list = new Intl.ListFormat("en");
  const stopped = new Map<string, string[]>();
  for (const { agent, ticket } of notes.stops)
    stopped.set(agent, [...(stopped.get(agent) ?? []), ticket]);
  const fields = (names: string[]) =>
    `${list.format(names)} ${names.length === 1 ? "is" : "are"}`;
  const lines = [
    ...[...stopped].map(
      ([agent, tickets]) =>
        `${agent} stops working on ${list.format(tickets)}.`,
    ),
    notes.keeps === 1 && "1 ticket keeps its status.",
    notes.keeps > 1 && `${notes.keeps} tickets keep their status.`,
    !!notes.dropped_fields.length &&
      `${fields(notes.dropped_fields)} no longer asked for. Values already there stay.`,
    !!notes.added_fields.length &&
      `${fields(notes.added_fields)} asked for now.`,
  ].filter((line) => typeof line === "string");
  return lines.map((line) => (
    <p key={line} className="text-sm">
      {line}
    </p>
  ));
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
      <MoveNotes notes={review.answer.notes} />
    </DialogShell>
  );
}
