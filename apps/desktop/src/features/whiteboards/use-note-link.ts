import { useRef, useState } from "react";
import { toFailure } from "@/lib/api/bridge-failure";
import { failureText } from "@/lib/api/describe-failure";
import type { NoteTarget } from "./Whiteboards";

/** Follows links to boards and notes, and says which note the page is to show. */
export function useNoteLink(
  openBoard: (board: string | null) => void,
  /** The board on screen, if one is. */
  shown: string | null,
) {
  const key = useRef(0);
  const [target, setTarget] = useState<NoteTarget>();
  /** A note known to be where the board is about to be. */
  const show = (noteId: string | string[]) =>
    setTarget({ noteId, key: ++key.current });
  const open = (link: { board: string } | { note: string | string[] }) => {
    if ("board" in link) return openBoard(link.board);
    const asked = ++key.current;
    const noteId = link.note;
    // Wherever the notes are now; of several, the first still on a board.
    void import("./api-entry")
      .then(({ whiteboardApi }) =>
        Promise.allSettled([noteId].flat().map(whiteboardApi.note)),
      )
      .then((read) => {
        const found = read.find((each) => each.status === "fulfilled");
        if (found) {
          setTarget({ noteId, key: asked });
          return openBoard(found.value.board_id);
        }
        const { reason } = read[0] as PromiseRejectedResult;
        setTarget({
          noteId,
          key: asked,
          // A whole sentence: the page says it as it is.
          error:
            toFailure(reason).kind === "not_found"
              ? "Couldn’t open the note: it is in Trash or no longer exists."
              : failureText(reason, "open the note"),
        });
        // A board on screen stays, and its Chat with it.
        if (!shown) openBoard(null);
      });
  };
  return { target, show, open };
}
