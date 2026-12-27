import { useRef, useState } from "react";
import { toFailure } from "@/lib/api/bridge-failure";
import { whiteboardApi, type NoteChange, type NoteMove } from "./api";
import { tagNotes } from "./note-tags";
import { setNoteLink } from "./note-links";

/**
 * One of the person's own steps on a board. A later change adds its kind here
 * and its inverse in `apply`.
 */
export type Step =
  /** With the text each had: Undo leaves a note that says something else now. */
  | { kind: "add"; notes: readonly { id: string; body: string }[] }
  | { kind: "move"; moved: NoteMove }
  | { kind: "remove"; noteIds: string[] }
  | { kind: "link"; noteId: string; recordId: string }
  | { kind: "change"; before: NoteChange[]; after: NoteChange[] }
  /** A tag put on notes (`present`) or taken off them. */
  | { kind: "tag"; noteIds: string[]; tag: string; present: boolean }
  | { kind: "trash"; noteIds: string[]; trashed: boolean }
  | { kind: "trash-board"; boardId: string; trashed: boolean }
  | { kind: "connect"; from: string; to: string; connected: boolean }
  | {
      kind: "rename-group";
      boardId: string;
      id: string;
      before: string;
      after: string;
    };

/** Takes a step back (`undo`) or does it again. */
async function apply(step: Step, undo: boolean) {
  if (step.kind === "move")
    return void (await whiteboardApi.setMove(step.moved, undo));
  if (step.kind === "tag")
    return void (await tagNotes(
      step.noteIds,
      step.tag,
      step.present !== undo,
      true,
    ));
  if (step.kind === "change")
    return void (await whiteboardApi.change(undo ? step.before : step.after));
  if (step.kind === "trash")
    return whiteboardApi.setNotesTrashed(step.noteIds, step.trashed !== undo);
  if (step.kind === "trash-board")
    return whiteboardApi.setBoardTrashed(step.boardId, step.trashed !== undo);
  if (step.kind === "connect")
    return void (await whiteboardApi.connect(
      step.from,
      step.to,
      step.connected !== undo,
    ));
  if (step.kind === "rename-group")
    return void (await whiteboardApi.renameGroup(
      step.boardId,
      step.id,
      undo ? step.before : step.after,
    ));
  // The ticket or Document stays; only the note's link to it goes or returns.
  if (step.kind === "link")
    return void (await setNoteLink(step.noteId, step.recordId, !undo));
  if (step.kind === "remove") {
    for (const id of step.noteIds) await whiteboardApi.setWithdrawn(id, !undo);
    return;
  }
  // Every note that can go does; then the first refusal is told.
  let refused: { error: unknown } | undefined;
  for (const { id, body } of step.notes)
    await whiteboardApi
      .setWithdrawn(id, undo, undo ? body : undefined)
      .catch((error: unknown) => (refused ??= { error }));
  if (refused) throw refused.error;
}

type Stacks = { undo: Step[]; redo: Step[] };

/** This window's undo and redo, board by board: only what the person did here. */
export function useUndo(
  boardId: string,
  done: (step: Step, from: "undo" | "redo", ok: boolean) => void,
  failed: (error: unknown) => void,
) {
  const boards = useRef(new Map<string, Stacks>());
  // What the buttons read; the stacks themselves are for the handlers.
  const [depths, setDepths] = useState<
    Record<string, { undo: number; redo: number }>
  >({});
  const of = (id: string) => {
    let stacks = boards.current.get(id);
    if (!stacks) boards.current.set(id, (stacks = { undo: [], redo: [] }));
    return stacks;
  };
  const changed = (id: string) => {
    const stacks = of(id);
    setDepths((all) => ({
      ...all,
      [id]: { undo: stacks.undo.length, redo: stacks.redo.length },
    }));
  };
  const busy = useRef(false);
  /** Takes the top step of a board's stack, or the one named, if still there. */
  const move = async (
    from: "undo" | "redo",
    id = boardId,
    step = of(id)[from].at(-1),
  ) => {
    if (!step || !of(id)[from].includes(step) || busy.current) return;
    // A move is one step on two boards: it leaves and lands on both together.
    const settle = (to?: "undo" | "redo") => {
      for (const [board, stacks] of boards.current) {
        const at = stacks[from].indexOf(step);
        if (at < 0) continue;
        stacks[from].splice(at, 1);
        if (to) stacks[to].push(step);
        changed(board);
      }
    };
    busy.current = true;
    try {
      await apply(step, from === "undo");
      settle(from === "undo" ? "redo" : "undo");
      done(step, from, true);
    } catch (error) {
      failed(error);
      // A step whose note changed or went can never apply: it must not stand in
      // front of the steps under it.
      const { kind } = toFailure(error);
      if (kind === "conflict" || kind === "not_found") settle();
      done(step, from, false);
    } finally {
      busy.current = false;
    }
  };
  return {
    canUndo: Boolean(depths[boardId]?.undo),
    canRedo: Boolean(depths[boardId]?.redo),
    /** `also`: the second board that offers the same step. */
    did(step: Step, id = boardId, also?: string) {
      for (const board of also ? [id, also] : [id]) {
        const stacks = of(board);
        stacks.undo.push(step);
        stacks.redo = [];
        changed(board);
      }
    },
    undo: () => move("undo"),
    redo: () => move("redo"),
    /** What a message offers: the step it announced, whatever came after. */
    takeBack: (step: Step, id: string) => move("undo", id, step),
  };
}
