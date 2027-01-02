/**
 * The words typed in the field and whether a Send is on its way, by Design. Kept
 * outside the field, so that one opened again while a Send runs sees what it does.
 */
import { useSyncExternalStore } from "react";

const words = new Map<string, string>();
const sending = new Set<string>();
const sent = new Map<string, number>();
const omitted = new Map<string, ReadonlySet<string>>();
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => listeners.delete(listener);
};
const tell = () => {
  for (const listener of listeners) listener();
};

export const typedFor = (artifactId: string) => words.get(artifactId) ?? "";

export function keepTyped(artifactId: string, value: string) {
  words.set(artifactId, value);
  tell();
}

export const useTyped = (artifactId: string) =>
  useSyncExternalStore(subscribe, () => typedFor(artifactId));

/** False while a Send of this Design is already on its way. */
export function startSending(artifactId: string) {
  if (sending.has(artifactId)) return false;
  sending.add(artifactId);
  tell();
  return true;
}

export function doneSending(artifactId: string) {
  sending.delete(artifactId);
  tell();
}

export const useSending = (artifactId: string | null) =>
  useSyncExternalStore(
    subscribe,
    () => !!artifactId && sending.has(artifactId),
  );

/** Only a Send from this window moves its Discussion to the end. */
export function sentHere(artifactId: string) {
  sent.set(artifactId, (sent.get(artifactId) ?? 0) + 1);
  tell();
}

export const useSentHere = (artifactId: string) =>
  useSyncExternalStore(subscribe, () => sent.get(artifactId) ?? 0);

const noComments = new Set<string>();
const omissionKey = (artifactId: string) =>
  `ticketd.design-omitted.${artifactId}`;

function omittedFor(artifactId: string | null): ReadonlySet<string> {
  if (!artifactId) return noComments;
  const cached = omitted.get(artifactId);
  if (cached) return cached;
  let ids: ReadonlySet<string> = noComments;
  try {
    const saved: unknown = JSON.parse(
      localStorage.getItem(omissionKey(artifactId)) ?? "[]",
    );
    if (Array.isArray(saved))
      ids = new Set(saved.filter((id): id is string => typeof id === "string"));
  } catch {
    // The current window still remembers what was removed.
  }
  omitted.set(artifactId, ids);
  return ids;
}

export function omitHeld(
  artifactId: string,
  ids: readonly string[],
  omit: boolean,
) {
  const current = omittedFor(artifactId);
  if (!ids.some((id) => current.has(id) !== omit)) return;
  const next = new Set(current);
  for (const id of ids) {
    if (omit) next.add(id);
    else next.delete(id);
  }
  omitted.set(artifactId, next);
  try {
    localStorage.setItem(omissionKey(artifactId), JSON.stringify([...next]));
  } catch {
    // Keep the choice for this window.
  }
  tell();
}

export const useOmittedHeld = (artifactId: string | null) =>
  useSyncExternalStore(subscribe, () => omittedFor(artifactId));
