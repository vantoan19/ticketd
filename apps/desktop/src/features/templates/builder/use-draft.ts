import { useCallback, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { draftsClient, type StoredDraft } from "./draft-client";
import { readDraft, writeDraft, type Draft } from "./draft-model";

type History = { past: Draft[]; present: Draft; future: Draft[] };

/** How many changes can be taken back. */
const KEPT = 200;

/**
 * A draft that saves itself. Each change is kept in the window, so that it can
 * be undone and redone, and written as the draft's whole file. Saves go one
 * after the other; what waits is only the newest.
 */
export function useDraft(stored: StoredDraft) {
  const [history, setHistory] = useState<History>(() => ({
    past: [],
    present: readDraft(stored.file),
    future: [],
  }));
  const [missing, setMissing] = useState(stored.missing);
  const [changedElsewhere, setChangedElsewhere] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const current = useRef(history);
  const at = useRef({ id: stored.id, revision: stored.revision });
  const waiting = useRef<string | null>(null);
  const saving = useRef<Promise<void> | null>(null);

  const show = useCallback((next: History) => {
    current.current = next;
    setHistory(next);
  }, []);

  const write = useCallback(async () => {
    while (waiting.current !== null) {
      const file: string = waiting.current;
      waiting.current = null;
      try {
        const answer = await draftsClient.save(at.current, file);
        at.current = { id: answer.draft.id, revision: answer.draft.revision };
        setFailure(null);
        if (answer.kind === "changed") {
          // Somebody else saved it. Their draft stands; what the window had is gone.
          waiting.current = null;
          show({
            past: [],
            present: readDraft(answer.draft.file),
            future: [],
          });
          setChangedElsewhere(true);
        }
        if (waiting.current === null) setMissing(answer.draft.missing);
      } catch (reason) {
        waiting.current ??= file;
        setFailure(describeFailure(reason, "save the draft"));
        break;
      }
    }
  }, [show]);

  const flush = useCallback(
    () =>
      (saving.current ??= write().finally(() => {
        saving.current = null;
      })),
    [write],
  );

  /** Waits for what is being saved. False when something could not be. */
  const settled = useCallback(async () => {
    await flush();
    return waiting.current === null;
  }, [flush]);

  const save = useCallback(
    (draft: Draft) => {
      waiting.current = writeDraft(draft);
      setChangedElsewhere(false);
      void flush();
    },
    [flush],
  );

  /** Makes one change. A change that changes nothing is not saved or kept. */
  const edit = useCallback(
    <T>(change: (draft: Draft) => T): T => {
      const { past, present } = current.current;
      const next = structuredClone(present);
      const result = change(next);
      if (writeDraft(next) === writeDraft(present)) return result;
      show({
        past: [...past, present].slice(-KEPT),
        present: next,
        future: [],
      });
      save(next);
      return result;
    },
    [save, show],
  );

  const undo = useCallback(() => {
    const { past, present, future } = current.current;
    const last = past.at(-1);
    if (!last) return;
    show({
      past: past.slice(0, -1),
      present: last,
      future: [present, ...future],
    });
    save(last);
  }, [save, show]);

  const redo = useCallback(() => {
    const { past, present, future } = current.current;
    const [next, ...rest] = future;
    if (!next) return;
    show({ past: [...past, present], present: next, future: rest });
    save(next);
  }, [save, show]);

  return {
    id: stored.id,
    draft: history.present,
    missing,
    edit,
    undo,
    redo,
    canUndo: history.past.length > 0,
    canRedo: history.future.length > 0,
    changedElsewhere,
    dismissChanged: () => setChangedElsewhere(false),
    failure,
    retry: () => void flush(),
    settled,
  };
}

export type DraftEditing = ReturnType<typeof useDraft>;
