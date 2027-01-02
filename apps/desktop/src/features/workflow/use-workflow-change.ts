import { useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  ticketTypesClient,
  type SetupPreview,
  type SetupRequest,
  type WorkflowSetup,
} from "@/lib/api/ticket-types";
import type { StatusMoves } from "@/lib/api/workflow-contract";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads";
import { fillWorkflowSetup } from "@/lib/workspace-reads/workflow-setup";

export type SetupOperation = {
  request: SetupRequest;
  title: string;
  label: string;
  message: string;
  destructive?: boolean;
  onApplied?: (setup: WorkflowSetup) => void;
};

export type WorkflowReview = SetupOperation & {
  preview: SetupPreview;
  changed: boolean;
};

export function useWorkflowChange() {
  const line = useStatusLine();
  const wrote = useWrote();
  const inFlight = useRef(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [review, setReview] = useState<WorkflowReview | null>(null);
  const pending = useRef<{ key: string; id: string } | null>(null);

  async function apply(
    operation: SetupOperation,
    approval?: { basis: string; moves: StatusMoves },
  ) {
    if (inFlight.current) return;
    inFlight.current = true;
    setBusy(true);
    setFailure(null);
    const request = {
      ...operation.request,
      ...(approval && {
        basis: approval.basis,
        ...(Object.keys(approval.moves).length > 0 && {
          moves: approval.moves,
        }),
      }),
    };
    const key = JSON.stringify(request);
    if (pending.current?.key !== key)
      pending.current = { key, id: crypto.randomUUID() };
    try {
      const response = await ticketTypesClient.changeSetup(
        pending.current.id,
        request,
      );
      pending.current = null;
      if (response.kind === "review") {
        setReview({
          ...operation,
          preview: response,
          changed: approval !== undefined,
        });
        return;
      }
      void wrote({ fills: [fillWorkflowSetup(response.setup)] });
      setReview(null);
      operation.onApplied?.(response.setup);
      const undoId = crypto.randomUUID();
      line.show({
        message: operation.message,
        undo: async () => {
          const undone = await ticketTypesClient.undoSetup(
            undoId,
            response.change,
          );
          await wrote({ fills: [fillWorkflowSetup(undone.setup)] });
          if (undone.skipped_tickets.length > 0) {
            line.show({
              message: `Undone. ${plural(undone.skipped_tickets.length, "ticket")} kept a later change.`,
              wrap: true,
            });
          }
        },
      });
    } catch (reason) {
      const failure = describeFailure(reason, "change the workflow");
      setFailure(failure);
      if (!approval)
        line.show({
          message: `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          tone: "error",
        });
    } finally {
      inFlight.current = false;
      setBusy(false);
    }
  }

  function cancelReview() {
    if (inFlight.current) return;
    pending.current = null;
    setReview(null);
    setFailure(null);
  }

  return { apply, busy, failure, review, cancelReview };
}
