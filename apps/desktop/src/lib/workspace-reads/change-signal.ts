import { changesClient } from "@/lib/api/changes";

/**
 * How the reads module learns that the Workspace changed. `subscribe` calls
 * `onChange` each time the core's change token moved since the last time it was
 * seen. `onUnchanged` runs on ordinary polls with an unchanged token for
 * visible reads that track intermediate state. `catchUp` reads the token now
 * and counts it as seen, so the next poll does not repeat a local write’s refresh.
 */
export type ChangeSignal = {
  subscribe(onChange: () => void, onUnchanged?: () => void): () => void;
  catchUp(): Promise<void>;
};

const POLL_MS = 2000;

/**
 * The production signal: one poll of the core's single change token every two
 * seconds, so changes made by the CLI or an agent reach the screen within that
 * time while views never poll on their own. It polls only while someone is
 * subscribed, and keeps polling when the window is minimized because the core
 * delivers due reminders when the token is read.
 */
export function pollWorkspaceChanges(everyMs = POLL_MS): ChangeSignal {
  const listeners = new Map<() => void, (() => void) | undefined>();
  let last: number | null = null;
  let timer: number | undefined;
  // Answers can arrive out of order; only a newer read may replace `last`.
  let sent = 0;
  let applied = 0;

  /** Reads the token and compares it with the last one applied, if any. */
  const read = async (): Promise<boolean | undefined> => {
    const order = ++sent;
    const token = await changesClient.token();
    if (order < applied) return undefined;
    applied = order;
    const moved = last === null ? undefined : token !== last;
    last = token;
    return moved;
  };

  const poll = () =>
    void read()
      .then((moved) => {
        if (moved === undefined) return;
        for (const [onChange, onUnchanged] of [...listeners])
          (moved ? onChange : onUnchanged)?.();
      })
      .catch(() => {});

  return {
    subscribe(onChange, onUnchanged) {
      listeners.set(onChange, onUnchanged);
      if (listeners.size === 1) {
        poll();
        timer = window.setInterval(poll, everyMs);
      }
      return () => {
        listeners.delete(onChange);
        if (listeners.size === 0) {
          window.clearInterval(timer);
          last = null;
        }
      };
    },
    async catchUp() {
      await read();
    },
  };
}
