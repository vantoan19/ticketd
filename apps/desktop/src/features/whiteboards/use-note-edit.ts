import { useEffect, useEffectEvent, useRef, useState } from "react";
import { z } from "zod";
import { toFailure } from "@/lib/api/bridge-failure";
import { useDraftRecovery } from "@/lib/draft-recovery-context";
import type { Note } from "./api";
import type { useBoardNotes } from "./use-board-notes";

const schema = z.object({
  /** The note being edited, or null for one not saved yet. */
  id: z.string().nullable(),
  x: z.number(),
  y: z.number(),
  /** The note's pictures, which stay above what is being written. */
  pictures: z.string(),
  text: z.string(),
  /** Tags chosen before the note is first saved. */
  tags: z.array(z.string()).default([]),
  /** The body the writing started from. */
  was: z.string(),
});
export type NoteEdit = z.infer<typeof schema>;

/** The id a note has on the canvas before it is first saved. */
export const UNSAVED = "unsaved";

const PICTURE = /^\s*!\[[^\]]*\]\([^)]*\)\s*$/;

export function splitPictures(body: string) {
  const lines = body.split("\n");
  let at = 0;
  while (at < lines.length && (PICTURE.test(lines[at]!) || !lines[at]!.trim()))
    at++;
  return {
    pictures: lines.slice(0, at).join("\n").trim(),
    text: lines.slice(at).join("\n"),
  };
}

const joined = ({ pictures, text }: NoteEdit) =>
  [pictures, text.trimEnd()].filter(Boolean).join("\n\n");

/**
 * The note being written in place. What is typed is kept until it is saved
 * (ADR 0009); finishing saves it, and an empty note disappears.
 */
export function useNoteEdit(
  boardId: string | null,
  board: ReturnType<typeof useBoardNotes>,
  notes: readonly Note[] | undefined,
) {
  const recovery = useDraftRecovery();
  const owner = (id: string) => `note-edit:${id}`;
  const [state, setState] = useState<{ board: string; edit: NoteEdit } | null>(
    null,
  );
  // Finishing runs from events that outlive a render.
  const latest = useRef(state);
  const set = (next: typeof state) => {
    const previous = latest.current;
    latest.current = next;
    setState(next);
    const id = next?.board ?? previous?.board;
    if (id)
      void recovery
        .put(
          owner(id),
          next?.edit ?? null,
          next ? [joined(next.edit)].filter(Boolean) : [],
        )
        // The provider reports a failed write and keeps the text here.
        .catch(() => {});
  };

  // Writing that was cut short is still open when its board is next shown.
  const seen = useRef<string | null>(null);
  const resume = useEffectEvent((id: string) => {
    seen.current = id;
    const kept = recovery.read(owner(id), schema);
    if (kept && !latest.current) set({ board: id, edit: kept });
  });
  const ready = notes !== undefined;
  useEffect(() => {
    if (boardId && ready && seen.current !== boardId) resume(boardId);
  }, [boardId, ready]);

  const finish = () => {
    const open = latest.current;
    if (!open) return;
    const { edit } = open;
    const body = joined(edit);
    set(null);
    const note = board.list.find((item) => item.id === edit.id);
    const place = { kind: "at" as const, x: edit.x, y: edit.y };
    if (!edit.id) {
      if (body) void board.add(open.board, body, place, edit.tags);
    } else if (!body) {
      if (note) void board.remove(note);
    } else if (body !== edit.was.trimEnd()) {
      // What was written is never lost: if the note changed or went meanwhile,
      // it lands beside where the note was.
      const beside = () => {
        void board.add(
          open.board,
          body,
          { kind: "at", x: edit.x + 20, y: edit.y + 20 },
          note?.tags ?? edit.tags,
        );
        return true;
      };
      if (!note) beside();
      else
        board.commit(
          [{ id: edit.id, body, was: edit.was }],
          board.list,
          (error) => toFailure(error).kind === "conflict" && beside(),
        );
    }
  };

  return {
    /** What is open on `boardId`. */
    editing: state && state.board === boardId ? state.edit : null,
    begin(note: Note) {
      if (latest.current?.edit.id === note.id) return;
      finish();
      set({
        board: note.board_id,
        edit: {
          id: note.id,
          x: note.x,
          y: note.y,
          ...splitPictures(note.body),
          tags: [],
          was: note.body,
        },
      });
    },
    beginAt(board: string, x: number, y: number) {
      finish();
      set({
        board,
        edit: {
          id: null,
          x: Math.round(x),
          y: Math.round(y),
          pictures: "",
          text: "",
          tags: [],
          was: "",
        },
      });
    },
    type(text: string) {
      const open = latest.current;
      if (open) set({ ...open, edit: { ...open.edit, text } });
    },
    /** A tag chosen for a note that is not saved yet. */
    tag(name: string) {
      const open = latest.current;
      if (open && !open.edit.tags.includes(name))
        set({
          ...open,
          edit: { ...open.edit, tags: [...open.edit.tags, name] },
        });
    },
    finish,
  };
}
