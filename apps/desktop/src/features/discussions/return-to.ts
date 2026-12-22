/** The way back from a discussion's Chat to the passage it is about. */
import { useSyncExternalStore } from "react";

type Return = { documentId: string; discussionId: string };

let pending: Return | null = null;
const listeners = new Set<() => void>();

function publish(next: Return | null) {
  pending = next;
  for (const listener of listeners) listener();
}

export const returnToDiscussion = (to: Return) => publish(to);
export const returned = () => publish(null);

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

/** The discussion to show on this Document, until {@link returned}. */
export function useReturnedDiscussion(documentId: string | null) {
  return useSyncExternalStore(subscribe, () =>
    pending && pending.documentId === documentId ? pending.discussionId : null,
  );
}
