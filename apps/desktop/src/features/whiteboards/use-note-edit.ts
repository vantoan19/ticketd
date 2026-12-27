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
  /** Names the save, so that trying it again cannot add it twice. */
  request: z.string(),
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
 * The note being written on a board, and those written whose save has not
 * succeeded yet.
 */
const keptSchema = z.object({
  open: schema.nullable(),
  unsaved: z.array(schema),
});
type Kept = z.infer<typeof keptSchema>;

const NOTHING: Kept = { open: null, unsaved: [] };

const without = (edits: readonly NoteEdit[], edit: NoteEdit) =>
  edits.filter((item) => item.request !== edit.request);

/**
 * The note being written in place. What is typed is kept until its save has
 * succeeded (ADR 0009); finishing saves it, and an empty note disappears. A
 * save that fails opens the note again, or after the one being written now.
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
  const show = (next: typeof state) => {
    latest.current = next;
    setState(next);
  };
  // What this window has kept: newer than what is stored.
  const boards = useRef(new Map<string, Kept>());
  const of = (id: string) =>
    boards.current.get(id) ?? recovery.read(owner(id), keptSchema) ?? NOTHING;
  const keep = (id: string, next: Kept) => {
    boards.current.set(id, next);
    const all = [...(next.open ? [next.open] : []), ...next.unsaved];
    void recovery
      .put(owner(id), all.length ? next : null, all.map(joined).filter(Boolean))
      // The provider reports a failed write and keeps the text here.
      .catch(() => {});
  };
  const open = (id: string, edit: NoteEdit) => {
    keep(id, { open: edit, unsaved: without(of(id).unsaved, edit) });
    show({ board: id, edit });
  };

  // Saves on their way: their text waits for the answer.
  const saving = useRef(new Set<string>());
  const [failures, setFailures] = useState(0);
  // Writing that was cut short, or not saved, opens when nothing else is open.
  const resume = useEffectEvent((id: string) => {
    if (latest.current?.board === id) return;
    const kept = of(id);
    const next =
      kept.open ??
      kept.unsaved.find((item) => !saving.current.has(item.request));
    if (next) open(id, next);
  });
  const ready = notes !== undefined;
  const idle = state?.board !== boardId;
  useEffect(() => {
    if (boardId && ready && idle) resume(boardId);
  }, [boardId, ready, idle, failures]);

  /** Whether `body` is now on the board, or the new note that holds it. */
  const save = async (id: string, edit: NoteEdit, body: string) => {
    // A rewrite that lands beside its note keeps that note's tags.
    const tags = board.list.find((item) => item.id === edit.id)?.tags;
    const beside = (by: number) =>
      board.add(
        id,
        body,
        { kind: "at", x: edit.x + by, y: edit.y + by },
        edit.request,
        tags ?? edit.tags,
        edit.id ?? undefined,
      );
    if (!edit.id) return beside(0);
    // What was written is never lost: if the note changed or went meanwhile,
    // it lands beside where the note was.
    if (!board.list.some((item) => item.id === edit.id)) return beside(20);
    let conflict = false;
    const saved = await board.commit(
      // An agent may have rewritten it meanwhile: these words stay here.
      [{ id: edit.id, body, was: edit.was, keep_mine: true }],
      board.list,
      (error) => (conflict = toFailure(error).kind === "conflict"),
    );
    return saved || (conflict && beside(20));
  };

  /** A note being saved comes back once it is on the board. */
  const finish = () => {
    const current = latest.current;
    if (!current) return;
    const { board: id, edit } = current;
    show(null);
    // Another board's notes are not loaded: it stays kept until that one shows.
    if (id !== boardId) return;
    const body = joined(edit);
    const note = board.list.find((item) => item.id === edit.id);
    const rest = without(of(id).unsaved, edit);
    if (!body || body === note?.body || body === edit.was.trimEnd()) {
      keep(id, { open: null, unsaved: rest });
      if (!body && note) void board.remove(note);
      return;
    }
    saving.current.add(edit.request);
    keep(id, { open: null, unsaved: [...rest, edit] });
    return save(id, edit, body).then((saved) => {
      saving.current.delete(edit.request);
      // Opened again meanwhile, it is kept as what is open.
      if (!saved) {
        setFailures((count) => count + 1);
        return null;
      }
      const now = of(id);
      keep(id, { ...now, unsaved: without(now.unsaved, edit) });
      return saved === true ? null : saved;
    });
  };

  return {
    /** What is open on `boardId`. */
    editing: state && state.board === boardId ? state.edit : null,
    begin(note: Note) {
      if (latest.current?.edit.id === note.id) return;
      finish();
      open(note.board_id, {
        id: note.id,
        x: note.x,
        y: note.y,
        ...splitPictures(note.body),
        tags: note.tags ?? [],
        was: note.body,
        request: crypto.randomUUID(),
      });
    },
    beginAt(board: string, x: number, y: number) {
      finish();
      open(board, {
        id: null,
        x: Math.round(x),
        y: Math.round(y),
        pictures: "",
        text: "",
        tags: [],
        was: "",
        request: crypto.randomUUID(),
      });
    },
    type(text: string) {
      const current = latest.current;
      if (!current || current.edit.text === text) return;
      // Other words are another request.
      open(current.board, {
        ...current.edit,
        text,
        request: crypto.randomUUID(),
      });
    },
    /** A tag chosen for a note that is not saved yet. */
    tag(name: string) {
      const current = latest.current;
      if (!current || current.edit.tags.includes(name)) return;
      // Other tags are another request.
      open(current.board, {
        ...current.edit,
        tags: [...current.edit.tags, name],
        request: crypto.randomUUID(),
      });
    },
    finish,
  };
}
