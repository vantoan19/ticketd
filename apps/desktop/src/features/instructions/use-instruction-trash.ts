import { useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { documents, type DocumentSummary } from "@/features/documents/api";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { instructions } from "./api";

type Target = Pick<DocumentSummary, "id" | "heading" | "role">;
type MoveOptions = {
  /** Closes the saved editor so the pane's outcome and Retry are reachable. */
  onSettled?: () => void;
};

/** Runs an instruction Trash transition and reports it in the pane's status line. */
export function useInstructionTrash() {
  const wrote = useWrote();
  const statusLine = useStatusLine();
  const running = useRef(false);
  const [pendingId, setPendingId] = useState<string | null>(null);

  async function setTrashed(
    target: Target,
    trashed: boolean,
    options: MoveOptions = {},
    requestId = crypto.randomUUID(),
  ) {
    if (running.current) return;
    running.current = true;
    setPendingId(target.id);
    const restored = { message: `Restored ${target.heading}` };
    try {
      let wasActive: boolean | undefined;
      if (trashed && target.role?.kind === "workflow_guide")
        wasActive = await instructions.trashGuide(target.id, requestId);
      else await documents.setTrashed(target.id, trashed, requestId);
      await wrote();
      if (trashed) {
        const undoRequestId = crypto.randomUUID();
        statusLine.show({
          message: `Moved ${target.heading} to Trash`,
          undo: async () => {
            if (wasActive !== undefined)
              await instructions.undoTrashGuide(
                target.id,
                wasActive,
                undoRequestId,
              );
            else await documents.setTrashed(target.id, false, undoRequestId);
            await wrote();
            statusLine.show(restored);
          },
        });
      } else statusLine.show(restored);
    } catch (reason) {
      const failure = describeFailure(
        reason,
        trashed
          ? `move ${target.heading} to Trash`
          : `restore ${target.heading}`,
      );
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: {
            label: "Retry",
            run: () => setTrashed(target, trashed, options, requestId),
          },
        }),
      });
    } finally {
      setPendingId(null);
      running.current = false;
      options.onSettled?.();
    }
  }

  return { pendingId, setTrashed };
}
