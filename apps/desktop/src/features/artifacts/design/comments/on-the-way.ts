/**
 * The words typed in the field and whether a Send is on its way, by Design. Kept
 * outside the field, so that one opened again while a Send runs sees what it does.
 */
import { useSyncExternalStore } from "react";

const words = new Map<string, string>();
const sending = new Set<string>();
const sent = new Map<string, number>();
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
