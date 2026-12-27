import { useStatusLine } from "@/components/ui/use-status-line";
import { useMainObjectTabs } from "@/features/tabs/main-object-tabs-context";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { failureText } from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import {
  SCRATCHPAD_BOARD_ID,
  whiteboardApi,
  type Board,
  type Note,
} from "./api";
import type { Step, useUndo } from "./use-undo";

/** Moving notes and boards to Trash and back: each is a step to undo. */
export function useTrash({
  undo,
  onBoard,
}: {
  undo: ReturnType<typeof useUndo>;
  onBoard: (board: string | null) => void;
}) {
  const wrote = useWrote();
  const statusLine = useStatusLine();
  const tabs = useMainObjectTabs();
  const ending = useOwnerEndingGuard();
  const run = async (what: string, work: () => Promise<void>) => {
    try {
      await work();
    } catch (error) {
      statusLine.show({
        tone: "error",
        message: failureText(error, what),
      });
    }
  };
  /** Puts the step on a board's stack and offers to take back that one. */
  const announce = (message: string, step: Step, boardId: string) => {
    undo.did(step, boardId);
    statusLine.show({ message, undo: () => undo.takeBack(step, boardId) });
  };
  const restored = (message: string, open?: () => void) =>
    statusLine.show({
      message,
      ...(open && { action: { label: "Open", run: open } }),
    });
  return {
    notes: (ids: readonly string[], boardId: string) =>
      run("move that to Trash", async () => {
        await whiteboardApi.setNotesTrashed([...ids], true);
        announce(
          `Moved ${ids.length > 1 ? `${ids.length} notes` : "the note"} to Trash`,
          { kind: "trash", noteIds: [...ids], trashed: true },
          boardId,
        );
        await wrote();
      }),
    /** Its Terminals and Browser tabs stop and its tabs clear; Chats stay. */
    board: async (id: string, name: string) => {
      const trash = () =>
        run("move the board to Trash", async () => {
          await whiteboardApi.setBoardTrashed(id, true);
          // Closed one by one, so + can bring the Chats back.
          const store = tabs.registry.forOwner({ kind: "board", id });
          store.closeToRight(null);
          store.setPanelOpen(false);
          onBoard(null);
          // Undone from the gallery, where this leaves the person.
          announce(
            `Moved ${name} to Trash`,
            { kind: "trash-board", boardId: id, trashed: true },
            SCRATCHPAD_BOARD_ID,
          );
          await wrote();
        });
      await run("move the board to Trash", async () => {
        await ending.guard(
          { owner: { kind: "board", id }, name, action: "trash" },
          trash,
        );
      });
    },
    restoreNote: (note: Note, board: Board, open: () => void) =>
      run("restore the note", async () => {
        await whiteboardApi.setNotesTrashed([note.id], false);
        undo.did(
          { kind: "trash", noteIds: [note.id], trashed: false },
          board.id,
        );
        restored(`Restored the note to ${board.name}`, open);
        await wrote();
      }),
    /** `open` is left out when the board is already on screen. */
    restoreBoard: (board: Board, open?: () => void) =>
      run("restore the board", async () => {
        await whiteboardApi.setBoardTrashed(board.id, false);
        undo.did(
          { kind: "trash-board", boardId: board.id, trashed: false },
          board.id,
        );
        restored(`Restored ${board.name}`, open);
        await wrote();
      }),
    dialog: ending.dialog,
  };
}
