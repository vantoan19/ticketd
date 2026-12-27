import { useEffect, useRef, useState, type ComponentType } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { failureText } from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { SCRATCHPAD_BOARD_ID, TRASH, trashRead, type Trashed } from "./api";
import type { View } from "./board-view";
import { TrashedBoard } from "./TrashedBoard";
import { TrashPage } from "./TrashPage";
import { useTrash } from "./use-trash";
import { useUndo, type Step } from "./use-undo";
import type { Props } from "./Whiteboards";

/** The notes a step brought back, as opposed to taking away or changing. */
function putBack(step: Step, from: "undo" | "redo") {
  const undone = from === "undo";
  if (step.kind === "move")
    return (undone ? step.moved.before : step.moved.after).map(
      (place) => place.id,
    );
  if (step.kind === "trash" && step.trashed === undone) return step.noteIds;
  if (step.kind === "remove" && undone) return step.noteIds;
  if (step.kind === "add" && !undone) return step.notes.map((note) => note.id);
  return undefined;
}

export type PageProps = Props & {
  undo: ReturnType<typeof useUndo>;
  trash: ReturnType<typeof useTrash>;
  /** Notes the last undo or redo put back on a board. */
  returned?: readonly string[] | undefined;
  /** Where the open board was looking when it was restored. */
  kept?: View | undefined;
};

/**
 * The gallery and its boards, Trash, or a board in Trash. Undo and redo live
 * here, so going to Trash and back keeps them.
 */
export function WhiteboardRoutes({
  page: Page,
  ...props
}: Props & { page: ComponentType<PageProps> }) {
  const { board, onBoard, target } = props;
  const wrote = useWrote();
  const statusLine = useStatusLine();
  // A message's Undo outlives the render it was made in.
  const shown = useRef(board);
  useEffect(() => {
    shown.current = board;
  }, [board]);
  const [returned, setReturned] = useState<readonly string[]>();
  const undo = useUndo(
    board ?? SCRATCHPAD_BOARD_ID,
    (step, from, ok) => {
      void wrote();
      if (!ok) return;
      const back = putBack(step, from);
      if (back) setReturned(back);
      // Undoing a move that made its board takes that board away.
      if (
        step.kind === "move" &&
        from === "undo" &&
        step.moved.created &&
        shown.current === step.moved.board_id
      )
        onBoard(step.moved.before[0]?.board_id ?? null);
    },
    (error) =>
      statusLine.show({
        message: failureText(error, "undo that"),
        tone: "error",
      }),
  );
  const trash = useTrash({ undo, onBoard });
  const bin = useRead(trashRead, null);
  const inTrash = bin.value;
  // Until Trash is read, a named board may be one to read and not to edit.
  const unknown =
    board !== null && board !== SCRATCHPAD_BOARD_ID && !inTrash && !bin.failure;
  const gone = inTrash?.find((item) => !item.note && item.board.id === board);
  const [restored, setRestored] = useState<{ board: string; view: View }>();
  // A note asked for before Trash was opened is not asked for again.
  const [spent, setSpent] = useState<number>();
  if ((board === TRASH || gone) && target && spent !== target.key)
    setSpent(target.key);
  if (restored && board !== restored.board) setRestored(undefined);

  const restore = ({ note, board: from }: Trashed) =>
    void (note
      ? trash.restoreNote(note, from, () => onBoard(from.id))
      : trash.restoreBoard(from, () => onBoard(from.id)));

  return (
    <>
      {board === TRASH ? (
        <TrashPage
          onBack={() => onBoard(null)}
          onOpenBoard={onBoard}
          onRestore={restore}
        />
      ) : gone ? (
        <TrashedBoard
          key={gone.board.id}
          board={gone.board}
          active={props.active}
          onBack={() => onBoard(TRASH)}
          onRestore={(view) => {
            setRestored({ board: gone.board.id, view });
            void trash.restoreBoard(gone.board);
          }}
        />
      ) : unknown ? null : (
        <Page
          {...props}
          target={target?.key === spent ? undefined : target}
          undo={undo}
          trash={trash}
          returned={returned}
          kept={restored?.view}
        />
      )}
      {trash.dialog}
    </>
  );
}
