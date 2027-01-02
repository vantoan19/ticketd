import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { draftsClient, type StoredDraft } from "./draft-client";
import {
  keepIds,
  plainFile,
  readDraft,
  writeDraft,
  type Draft,
} from "./draft-model";
import {
  carry,
  changesBetween,
  equal,
  takeFrom,
  type Change,
  type Json,
} from "./merge";

/**
 * The draft at one moment. `before` is the draft without the changes its Chat
 * made and nobody decided on; null when there is none.
 */
type Snapshot = { draft: Draft; before: string | null };
type History = { past: Snapshot[]; present: Snapshot; future: Snapshot[] };

/** How many changes can be taken back. */
const KEPT = 200;

const json = (file: string) => JSON.parse(file) as Json;

/** `before` as it is kept: null once it says the same as the draft. */
function undecided(before: Json | null, file: string): string | null {
  if (before === null) return null;
  const text = plainFile(JSON.stringify(before));
  return equal(json(text), json(file)) ? null : text;
}

const readStored = (stored: StoredDraft) => {
  const file = plainFile(stored.file);
  return {
    file,
    before: undecided(stored.before ? json(stored.before) : null, file),
  };
};

/**
 * A draft that saves itself. Each change is kept in the window, so that it can
 * be undone and redone, and written as the draft's whole file. Saves go one
 * after the other; what waits is only the newest.
 *
 * Its Chat saves it too. A newer draft is taken over as it arrives, with your
 * changes that are not saved yet made in it again.
 */
export function useDraft(stored: StoredDraft) {
  const [history, setHistory] = useState<History>(() => ({
    past: [],
    present: {
      draft: readDraft(stored.file),
      before: readStored(stored).before,
    },
    future: [],
  }));
  const [missing, setMissing] = useState(stored.missing);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const current = useRef(history);
  const at = useRef({ id: stored.id, revision: stored.revision });
  /** The file the window's changes are made on: the last one read or saved. */
  const base = useRef(plainFile(stored.file));
  const latest = useRef(stored);
  const waiting = useRef<{ file: string; before: string | null } | null>(null);
  const saving = useRef<Promise<void> | null>(null);

  const show = useCallback((next: History) => {
    current.current = next;
    setHistory(next);
  }, []);

  /** Takes over a newer draft and keeps what the window changed. */
  const adopt = useCallback(
    (newer: StoredDraft) => {
      const theirs = readStored(newer);
      const was = json(base.current);
      const now = json(theirs.file);
      const { past, present, future } = current.current;

      const onto = (draft: Draft): Draft => {
        const merged = carry(json(writeDraft(draft)), was, now, true);
        return keepIds(draft, readDraft(JSON.stringify(merged)));
      };
      const mine = json(writeDraft(present.draft));
      const draft = onto(present.draft);
      const file = writeDraft(draft);
      const before = undecided(
        theirs.before ? carry(json(theirs.before), was, mine, false) : null,
        file,
      );
      // An earlier moment never had the newer changes: they are undecided there.
      const again = (moment: Snapshot): Snapshot => {
        const next = onto(moment.draft);
        const without = moment.before ?? writeDraft(moment.draft);
        return {
          draft: next,
          before: undecided(json(without), writeDraft(next)),
        };
      };

      at.current = { id: newer.id, revision: newer.revision };
      base.current = theirs.file;
      setMissing(newer.missing);
      show({
        past: past.map(again),
        present: { draft, before },
        future: future.map(again),
      });
      waiting.current = equal(json(file), now) ? null : { file, before };
    },
    [show],
  );

  const write = useCallback(async () => {
    let failed = false;
    while (!failed && waiting.current !== null) {
      const next: { file: string; before: string | null } = waiting.current;
      waiting.current = null;
      try {
        const answer = await draftsClient.save(
          at.current,
          next.file,
          next.before,
        );
        setFailure(null);
        if (answer.kind === "changed") adopt(answer.draft);
        else {
          at.current = {
            id: answer.draft.id,
            revision: answer.draft.revision,
          };
          base.current = next.file;
          if (waiting.current === null) setMissing(answer.draft.missing);
        }
      } catch (reason) {
        waiting.current ??= next;
        setFailure(describeFailure(reason, "save the draft"));
        failed = true;
      }
      // One that arrived while a save was on its way.
      if (
        waiting.current === null &&
        latest.current.revision > at.current.revision
      )
        adopt(latest.current);
    }
  }, [adopt]);

  const flush = useCallback(
    () =>
      (saving.current ??= write().finally(() => {
        saving.current = null;
      })),
    [write],
  );

  useEffect(() => {
    latest.current = stored;
    if (saving.current || stored.revision <= at.current.revision) return;
    adopt(stored);
    void flush();
  }, [stored, adopt, flush]);

  /** Waits for what is being saved. False when something could not be. */
  const settled = useCallback(async () => {
    await flush();
    return waiting.current === null;
  }, [flush]);

  const save = useCallback(
    ({ draft, before }: Snapshot) => {
      waiting.current = { file: writeDraft(draft), before };
      void flush();
    },
    [flush],
  );

  const push = useCallback(
    (next: Snapshot) => {
      const { past, present } = current.current;
      show({
        past: [...past, present].slice(-KEPT),
        present: next,
        future: [],
      });
      save(next);
    },
    [save, show],
  );

  /** Makes one change. A change that changes nothing is not saved or kept. */
  const edit = useCallback(
    <T>(change: (draft: Draft) => T): T => {
      const { present } = current.current;
      const draft = structuredClone(present.draft);
      const result = change(draft);
      const [was, now] = [writeDraft(present.draft), writeDraft(draft)];
      if (was === now) return result;
      // What you change yourself is not one of the Chat's changes.
      const before = undecided(
        present.before
          ? carry(json(present.before), json(was), json(now), false)
          : null,
        now,
      );
      push({ draft, before });
      return result;
    },
    [push],
  );

  /** Ends the review: the changes named go back, the others are kept. */
  const decide = useCallback(
    (takeBack: readonly Change[]) => {
      const { present } = current.current;
      if (present.before === null) return;
      const was = json(present.before);
      const file = takeBack.reduce(
        (into, change) => takeFrom(into, was, change),
        json(writeDraft(present.draft)),
      );
      push({
        draft: keepIds(present.draft, readDraft(JSON.stringify(file))),
        before: null,
      });
    },
    [push],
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

  const { draft, before } = history.present;
  const changes = useMemo(
    () => (before ? changesBetween(json(before), json(writeDraft(draft))) : []),
    [before, draft],
  );

  return {
    id: stored.id,
    draft,
    before,
    changes,
    decide,
    missing,
    edit,
    undo,
    redo,
    canUndo: history.past.length > 0,
    canRedo: history.future.length > 0,
    failure,
    retry: () => void flush(),
    settled,
  };
}

export type DraftEditing = ReturnType<typeof useDraft>;
