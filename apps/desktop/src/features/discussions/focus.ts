/**
 * Asks the Document that owns a discussion to show it, such as from a ticket made
 * out of it. The request waits until that Document is on screen.
 */
export type DiscussionRequest = { documentId: string; discussionId: string };

let pending: DiscussionRequest | null = null;
const listeners = new Set<() => void>();

const change = (next: DiscussionRequest | null) => {
  pending = next;
  for (const listener of listeners) listener();
};

export const requestDiscussion = (request: DiscussionRequest) =>
  change(request);
export const takeDiscussionRequest = () => change(null);
export const pendingDiscussionRequest = () => pending;
export const onDiscussionRequest = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};
