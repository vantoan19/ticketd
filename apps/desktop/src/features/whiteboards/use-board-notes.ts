import { failureText } from "@/lib/api/describe-failure";
import { useMemo, useRef, useState } from "react";
import { whiteboardApi, type Note, type NoteChange, type Place } from "./api";
import { tagNotes } from "./note-tags";
import type { useUndo } from "./use-undo";

type Patch = Partial<
  Pick<Note, "body" | "x" | "y" | "width" | "color" | "group">
>;

const patchOf = ({ body, x, y, width, color, group }: NoteChange): Patch => ({
  ...(body !== undefined && { body }),
  ...(x !== undefined && { x }),
  ...(y !== undefined && { y }),
  ...(width !== undefined && { width }),
  ...(color !== undefined && { color: color || null }),
  ...(group !== undefined && { group: group || null }),
});

/** The same fields as `change`, as the note has them now: its way back. */
function before(change: NoteChange, note: Note): NoteChange {
  return {
    id: note.id,
    // The earlier text goes back with the name of who wrote it.
    ...(change.body !== undefined && {
      body: note.body,
      was: change.body,
      mark: { author: note.author ?? null, chat_id: note.chat_id ?? null },
    }),
    ...(change.x !== undefined && { x: note.x }),
    ...(change.y !== undefined && { y: note.y }),
    ...(change.width !== undefined && { width: note.width }),
    ...(change.color !== undefined && { color: note.color ?? "" }),
    ...(change.group !== undefined && { group: note.group ?? "" }),
  };
}

const differs = (change: NoteChange, note: Note) =>
  Object.entries(patchOf(change)).some(
    // A note with no group may not say so at all.
    ([field, value]) => (note[field as keyof Patch] ?? null) !== value,
  );

/**
 * One board's notes as the person sees them: a change shows at once, is saved in
 * the order it was made, and becomes one step to undo.
 */
export function useBoardNotes({
  notes,
  undo,
  wrote,
  fail,
}: {
  notes: readonly Note[];
  undo: ReturnType<typeof useUndo>;
  wrote: () => Promise<void>;
  fail: (message: string) => void;
}) {
  const [patches, setPatches] = useState<ReadonlyMap<string, Patch>>(new Map());
  const list = useMemo(
    () =>
      patches.size
        ? notes.map((note) => {
            const patch = patches.get(note.id);
            return patch ? { ...note, ...patch } : note;
          })
        : notes,
    [notes, patches],
  );
  const queue = useRef(Promise.resolve());
  const pending = useRef(new Map<string, number>());

  /** Shown at once; nothing is saved. A drag shows its way with this. */
  const show = (changes: readonly NoteChange[]) =>
    setPatches((now) => {
      const next = new Map(now);
      for (const change of changes)
        next.set(change.id, { ...next.get(change.id), ...patchOf(change) });
      return next;
    });
  const forget = (ids: readonly string[]) =>
    setPatches((now) => {
      const next = new Map(now);
      for (const id of ids) next.delete(id);
      return next;
    });

  /**
   * Save `changes` as one step, and say whether they were. `saved` is how the notes were before anything
   * was shown, when a drag has shown them elsewhere since.
   */
  const commit = (
    changes: readonly NoteChange[],
    saved: readonly Note[] = list,
    refused?: (error: unknown) => boolean,
  ) => {
    const found = new Map(saved.map((note) => [note.id, note]));
    const real = changes.filter((change) => {
      const note = found.get(change.id);
      return note && differs(change, note);
    });
    const ids = changes.map((change) => change.id);
    if (!real.length) {
      forget(ids);
      return Promise.resolve(true);
    }
    show(real);
    const step = {
      kind: "change" as const,
      before: real.map((change) => before(change, found.get(change.id)!)),
      after: [...real],
    };
    for (const id of ids)
      pending.current.set(id, (pending.current.get(id) ?? 0) + 1);
    const result = queue.current.then(async () => {
      let saved = false;
      try {
        await whiteboardApi.change([...real]);
        saved = true;
        undo.did(step, found.get(real[0]!.id)!.board_id);
        await wrote();
      } catch (error) {
        if (!refused?.(error)) fail(failureText(error, "change the note"));
      }
      const done = ids.filter((id) => {
        const left = pending.current.get(id)! - 1;
        pending.current.set(id, left);
        return !left;
      });
      if (done.length) forget(done);
      return saved;
    });
    queue.current = result.then(() => {});
    return result;
  };

  /** A new note, as one step to undo. */
  const add = async (
    boardId: string,
    body: string,
    place: Place,
    requestId?: string,
    tags?: readonly string[],
    copyOf?: string,
  ) => {
    try {
      const note = await whiteboardApi.add(
        boardId,
        body,
        place,
        requestId,
        tags,
        undefined,
        copyOf,
      );
      undo.did({ kind: "add", noteIds: [note.id] }, boardId);
      await wrote();
      return note;
    } catch (error) {
      fail(failureText(error, "add the note"));
      return null;
    }
  };

  const duplicate = async (ids: string[]) => {
    try {
      const copies = await whiteboardApi.duplicate(ids);
      undo.did(
        { kind: "add", noteIds: copies.map((note) => note.id) },
        copies[0]?.board_id,
      );
      await wrote();
      return copies;
    } catch (error) {
      fail(failureText(error, "duplicate the notes"));
      return [];
    }
  };

  /** Put a tag on notes or take it off, as one step to undo. */
  const tag = async (
    boardId: string,
    ids: readonly string[],
    name: string,
    present: boolean,
  ) => {
    try {
      const changed = await tagNotes(ids, name, present);
      if (changed.length)
        undo.did(
          {
            kind: "tag",
            noteIds: changed.map((note) => note.id),
            tag: name,
            present,
          },
          boardId,
        );
      await wrote();
    } catch (error) {
      fail(failureText(error, "change the tags"));
    }
  };

  /** A note left empty leaves its board. */
  const remove = async (note: Note) => {
    try {
      await whiteboardApi.setWithdrawn(note.id, true);
      undo.did({ kind: "remove", noteIds: [note.id] }, note.board_id);
      await wrote();
    } catch (error) {
      fail(failureText(error, "remove the empty note"));
    }
  };

  return { list, show, commit, add, duplicate, remove, tag };
}
