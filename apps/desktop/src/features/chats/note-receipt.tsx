import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { RecordLink } from "@/components/ui/record-link";
import { useStatusLine } from "@/components/ui/use-status-line";
import {
  boardsRead,
  whiteboardApi,
  type NoteChange,
} from "@/features/whiteboards/api";
import { WhiteboardNavigation } from "@/features/documents/navigation";
import { toFailure } from "@/lib/api/bridge-failure";
import { failureText } from "@/lib/api/describe-failure";
import { useRead, useWrote } from "@/lib/workspace-reads";
import { RESTORED_NOTES, type RestoredNotes } from "./board-chat";
import type { RecordChange } from "./client";
import { noteWords } from "./model";

export type NotesChange = Extract<
  RecordChange,
  { kind: "notes_added" | "notes_rewritten" }
>;

/** "Added 3 notes": the count goes to those notes on their board. */
export function NoteSentence({ change }: { change: NotesChange }) {
  const openBoard = useContext(WhiteboardNavigation);
  const { verb, count, tail, ids } = noteWords(change);
  const show = () => openBoard?.({ note: ids });
  return (
    <>
      {verb}{" "}
      <span className="chat-records-notes">
        <RecordLink onClick={show}>{count}</RecordLink>
      </span>
      {tail}
    </>
  );
}

const many = (count: number) => (count === 1 ? "the note" : `${count} notes`);

/**
 * Puts the earlier text of rewritten notes back, with who wrote it. A note
 * written since the rewrite stays as it is.
 */
export function RestoreNotes({
  change,
  named = false,
  onBoard = false,
}: {
  change: Extract<NotesChange, { kind: "notes_rewritten" }>;
  /** Say how many notes, where the row does not make that plain. */
  named?: boolean;
  /** And on which board, where the turn rewrote on several. */
  onBoard?: boolean;
}) {
  const boardName = useRead(boardsRead, null).value?.find(
    (board) => board.id === change.board_id,
  )?.name;
  const statusLine = useStatusLine();
  const wrote = useWrote();
  const failed = (error: unknown, action: string) =>
    statusLine.show({ message: failureText(error, action), tone: "error" });
  const restore = async () => {
    const back: NoteChange[] = [];
    const again: NoteChange[] = [];
    let newer = 0;
    let there = 0;
    let gone = 0;
    try {
      for (const { id, before, after, mark } of change.notes) {
        try {
          const note = await whiteboardApi.note(id);
          if (note.body === before) {
            there += 1;
            continue;
          }
          const restore = { id, body: before, was: after, mark };
          await whiteboardApi.change([restore]);
          back.push({
            id,
            body: after,
            was: before,
            mark: {
              author: note.author ?? null,
              chat_id: note.chat_id ?? null,
            },
          });
          again.push(restore);
        } catch (error) {
          const { kind } = toFailure(error);
          if (kind === "conflict") newer += 1;
          else if (kind === "not_found") gone += 1;
          else throw error;
        }
      }
    } catch (error) {
      failed(error, "restore the note");
    }
    if (back.length) await wrote();
    const left = [
      newer &&
        `${many(newer)} changed since the rewrite and ${newer === 1 ? "was" : "were"} left as it is`,
      gone && `${many(gone)} ${gone === 1 ? "is" : "are"} no longer on a board`,
    ].filter(Boolean);
    const message = [
      back.length && `Restored ${many(back.length)}`,
      ...left,
      !back.length && !left.length && there && "Already restored",
    ]
      .filter(Boolean)
      .join(". ");
    if (!message) return;
    const said = message[0]!.toUpperCase() + message.slice(1);
    // The board on screen makes it one of the person's steps, with its own Undo.
    const event = new CustomEvent<RestoredNotes>(RESTORED_NOTES, {
      cancelable: true,
      detail: {
        boardId: change.board_id,
        step: back.length
          ? { kind: "change", before: back, after: again }
          : null,
        message: said,
      },
    });
    if (!window.dispatchEvent(event)) return;
    statusLine.show({
      message: said,
      ...(back.length > 0 && {
        action: {
          label: "Undo",
          run: () =>
            void whiteboardApi.change(back).then(
              () => wrote(),
              (error: unknown) => failed(error, "undo that"),
            ),
        },
      }),
    });
  };
  return (
    <Button
      variant="ghost"
      size="compact"
      data-named-restore={named || undefined}
      onClick={() => void restore()}
    >
      {named
        ? `Restore ${noteWords(change).count}${onBoard && boardName ? ` on ${boardName}` : ""}`
        : "Restore"}
    </Button>
  );
}
