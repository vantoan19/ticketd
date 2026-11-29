import { useRef, useState } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { documents, type DocumentSummary } from "@/features/documents/api";
import { describeFailure } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { instructions } from "./api";

type TrashTarget = Pick<DocumentSummary, "id" | "heading">;
type Target = TrashTarget & Pick<DocumentSummary, "role">;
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

  function showRestored(target: TrashTarget) {
    statusLine.show({ message: `Restored ${target.heading}` });
  }

  function showUndo(
    target: TrashTarget,
    undo: (requestId: string) => Promise<unknown>,
  ) {
    const requestId = crypto.randomUUID();
    statusLine.show({
      message: `Moved ${target.heading} to Trash`,
      undo: async () => {
        await undo(requestId);
        await wrote();
        showRestored(target);
      },
    });
  }

  async function restore(target: TrashTarget, requestId: string) {
    const document = await documents.setTrashed(target.id, false, requestId);
    await wrote();
    showRestored(target);
    return document;
  }

  async function changeGuideTrash(
    target: TrashTarget,
    trashed: boolean,
    requestId: string,
  ) {
    if (!trashed) return restore(target, requestId);
    const wasActive = await instructions.trashGuide(target.id, requestId);
    await wrote();
    showUndo(target, (undoId) =>
      instructions.undoTrashGuide(target.id, wasActive, undoId),
    );
  }

  async function setTrashed(
    target: Target,
    trashed: boolean,
    options: MoveOptions = {},
    requestId = crypto.randomUUID(),
  ) {
    if (running.current) return;
    running.current = true;
    setPendingId(target.id);
    try {
      if (target.role?.kind === "workflow_guide")
        await changeGuideTrash(target, trashed, requestId);
      else if (trashed) {
        await documents.setTrashed(target.id, true, requestId);
        await wrote();
        showUndo(target, (undoId) =>
          documents.setTrashed(target.id, false, undoId),
        );
      } else await restore(target, requestId);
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

  return { pendingId, setTrashed, changeGuideTrash };
}
