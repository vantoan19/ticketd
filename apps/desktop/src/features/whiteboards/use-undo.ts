import { useRef, useState } from "react";
import { whiteboardApi } from "./api";

/**
 * One of the person's own steps on a board. A later change adds its kind here
 * and its inverse in `apply`.
 */
export type Step = { kind: "add-note"; noteId: string };

/** Takes a step back (`undo`) or does it again. */
function apply(step: Step, undo: boolean) {
  switch (step.kind) {
    case "add-note":
      return whiteboardApi.setWithdrawn(step.noteId, undo);
  }
}

/** This window's undo and redo: only what the person did here. */
export function useUndo(done: () => void, failed: (error: unknown) => void) {
  const stacks = useRef<{ undo: Step[]; redo: Step[] }>({ undo: [], redo: [] });
  const [depth, setDepth] = useState({ undo: 0, redo: 0 });
  const busy = useRef(false);
  const count = () =>
    setDepth({
      undo: stacks.current.undo.length,
      redo: stacks.current.redo.length,
    });
  const move = async (from: "undo" | "redo") => {
    const step = stacks.current[from].at(-1);
    if (!step || busy.current) return;
    busy.current = true;
    try {
      await apply(step, from === "undo");
      stacks.current[from].pop();
      stacks.current[from === "undo" ? "redo" : "undo"].push(step);
      count();
      done();
    } catch (error) {
      failed(error);
    } finally {
      busy.current = false;
    }
  };
  return {
    canUndo: depth.undo > 0,
    canRedo: depth.redo > 0,
    did(step: Step) {
      stacks.current.undo.push(step);
      stacks.current.redo = [];
      count();
    },
    undo: () => move("undo"),
    redo: () => move("redo"),
  };
}
