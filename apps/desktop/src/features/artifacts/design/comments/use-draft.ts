/**
 * What one box holds, kept as it is typed. Saves run one after the other, so each one
 * writes on the revision the one before it left.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import {
  designWaiting,
  type DesignDraft,
  type DesignWaiting,
} from "@/lib/api/design-waiting";
import type { Size } from "./part";
import { sayingSize } from "./part";

const PAUSE_MS = 500;

export type DraftStart = Omit<DesignDraft, "revision"> & {
  revision?: number;
  /** Words only offered. Nothing waits until the person writes on. */
  offered?: string;
};

type Held = { words: string; note: boolean; wish: Size | null };

const wishOf = (start: DraftStart) =>
  (start.spot?.locator.kind === "design" && start.spot.locator.wish) || null;

export function useDraft(start: DraftStart, onKept: () => void) {
  const [held, setHeld] = useState<Held>(() => ({
    words: start.words,
    note: start.note,
    wish: wishOf(start),
  }));
  const [failed, setFailed] = useState(false);
  const [id, setId] = useState(start.discussion_id);
  const latest = useRef(held);
  const state = useRef({
    id: start.discussion_id,
    revision: start.revision ?? 0,
    saved: start.revision ? held : null,
    kept: null as DesignWaiting | null,
    /** Binned or said, so nothing is written any more. */
    closed: false,
    unsaved: false,
    chain: Promise.resolve(),
  });
  const { offered, ...first } = start;
  const from = useRef(first);
  const kept = useRef(onKept);

  const save = useCallback(() => {
    const now = state.current;
    now.chain = now.chain.then(async () => {
      const { words, note, wish } = latest.current;
      // Emptied words keep what was there; only the bin deletes.
      if (now.closed || !words.trim() || words === offered) return;
      const saved = now.saved;
      if (
        saved &&
        saved.words === words &&
        saved.note === note &&
        saved.wish === wish
      )
        return;
      const spot = from.current.spot;
      try {
        now.kept = await designWaiting.keep({
          ...from.current,
          discussion_id: now.id,
          revision: now.revision,
          words,
          note,
          spot:
            spot && spot.locator.kind === "design" && wish
              ? { ...spot, locator: { ...spot.locator, wish } }
              : spot,
        });
        now.id = now.kept.discussion_id;
        setId(now.id);
        now.revision = now.kept.revision;
        now.saved = { words, note, wish };
        now.unsaved = false;
        setFailed(false);
        kept.current();
        // Another window wrote too: show both texts.
        if (now.kept.words !== words.trim() && latest.current.words === words) {
          latest.current = { ...latest.current, words: now.kept.words };
          now.saved = latest.current;
          setHeld(latest.current);
        }
      } catch {
        now.unsaved = true;
        setFailed(true);
      }
    });
    return now.chain;
  }, [offered]);

  const change = useCallback((patch: Partial<Held>) => {
    latest.current = { ...latest.current, ...patch };
    setHeld(latest.current);
  }, []);
  const resize = useCallback(
    (wish: Size) =>
      change({ wish, words: sayingSize(latest.current.words, wish) }),
    [change],
  );

  useEffect(() => {
    const timer = setTimeout(() => void save(), PAUSE_MS);
    return () => clearTimeout(timer);
  }, [held, save]);
  // However the box closes, what was typed waits.
  useEffect(() => () => void save(), [save]);

  return {
    ...held,
    /** Nothing of the person's is written yet. */
    empty: !held.words.trim() || held.words === offered,
    /** Null until the words are kept once. */
    id,
    failed,
    change,
    resize,
    /** Writes what is held; false where that did not work. */
    keep: async () => {
      await save();
      return !state.current.unsaved;
    },
    /** The ID as last kept, also before this box has drawn it. */
    keptId: () => state.current.id,
    /** Writes what is held, and answers with its ID once it is kept. */
    flush: async () => {
      await save();
      const { id, closed, unsaved } = state.current;
      return latest.current.words.trim() && !closed && !unsaved ? id : null;
    },
    /** Stops writing, and answers with what was kept. */
    close: async () => {
      await state.current.chain;
      state.current.closed = true;
      return state.current.id;
    },
  };
}

export type Draft = ReturnType<typeof useDraft>;
