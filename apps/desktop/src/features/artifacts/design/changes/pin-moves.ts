/**
 * Where the comments of earlier versions are on a later one. It is worked out from the
 * later version's page and kept here; the comment itself is never changed.
 */
import { useMemo, useSyncExternalStore } from "react";
import type { PlaceMarks } from "../../preview-discussion";
import type { DesignPlace } from "../design-comments";

/** The place on this version, or null when it has none. */
let found: ReadonlyMap<string, DesignPlace | null> = new Map();
const listeners = new Set<() => void>();

const keyOf = (versionId: string, id: string) => `${versionId}/${id}`;

export const placeOn = (versionId: string, id: string) =>
  found.get(keyOf(versionId, id));

export function keepPlace(
  versionId: string,
  id: string,
  place: DesignPlace | null,
) {
  // A new map, so that whoever reads it draws again.
  found = new Map(found).set(keyOf(versionId, id), place);
  for (const listener of listeners) listener();
}

/** Draws again when a place was worked out. */
export const useMoves = () =>
  useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => found,
  );

/** The marks of a version with the earlier pins that found their part on it. */
export function useMovedPins(versionId: string, marks: PlaceMarks | undefined) {
  const moves = useMoves();
  return useMemo(() => {
    if (!marks?.older?.length) return marks;
    const moved = marks.older.flatMap((pin) => {
      const place = moves.get(keyOf(versionId, pin.id));
      return place ? [{ ...pin, locator: place }] : [];
    });
    return moved.length ? { ...marks, pins: [...marks.pins, ...moved] } : marks;
  }, [marks, versionId, moves]);
}
