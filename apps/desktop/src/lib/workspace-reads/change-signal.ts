import { listen } from "@tauri-apps/api/event";
import { changesClient } from "@/lib/api/changes";

/** Internal gate ensuring reads start after the token check they depend on. */
export const sampling = Symbol("sampling");

function samplingWindows(boundMs = 100) {
  type Window = ReturnType<typeof open>;
  const outstanding = new Set<Window>();
  function open() {
    let release!: () => void;
    const ready = new Promise<void>((resolve) => {
      release = resolve;
    });
    let timer: number | undefined;
    let bypassed = false;
    const current = {
      bypassed: (): boolean => bypassed,
      done(lost = false) {
        if (!outstanding.delete(current)) return;
        bypassed = lost;
        window.clearTimeout(timer);
        release();
      },
      wait() {
        timer ??= window.setTimeout(() => current.done(true), boundMs);
        return ready;
      },
    };
    outstanding.add(current);
    return current;
  }
  return {
    open,
    wait: () =>
      outstanding.size
        ? Promise.all([...outstanding].map((item) => item.wait()))
        : undefined,
  };
}

/**
 * How the reads module learns that the Workspace changed. `subscribe` calls
 * `onChange` each time the core's change token moved since the last time it was
 * seen. `onUnchanged` runs on ordinary polls with an unchanged token for
 * visible reads that track intermediate state. `onReconcile` runs when a first
 * baseline token arrives only after startup reads were already allowed through.
 * `catchUp` reads the token now and counts it as seen, so the next poll does
 * not repeat a local write’s refresh.
 */
export type ChangeSignal = {
  [sampling]?: ReturnType<typeof samplingWindows>;
  subscribe(
    onChange: () => void,
    onUnchanged?: () => void,
    onReconcile?: () => void,
  ): () => void;
  catchUp(): Promise<void>;
};

type PollOutcome = "changed" | "unchanged" | "reconcile" | "initial";

const POLL_MS = 2000;
const BASELINE_BOUND_MS = 100;

/**
 * The production signal: one poll of the core's single change token every two
 * seconds, so changes made by the CLI or an agent reach the screen within that
 * time while views never poll on their own. It polls only while someone is
 * subscribed, and keeps polling when the window is minimized because the core
 * delivers due reminders when the token is read.
 */
export function pollWorkspaceChanges(
  everyMs = POLL_MS,
  baselineBoundMs = BASELINE_BOUND_MS,
): ChangeSignal {
  const listeners = new Map<
    () => void,
    {
      onUnchanged: (() => void) | undefined;
      onReconcile: (() => void) | undefined;
    }
  >();
  let last: number | null = null;
  let timer: number | undefined;
  // Answers can arrive out of order; only a newer read may replace `last`.
  let sent = 0;
  let applied = 0;
  const windows = samplingWindows(baselineBoundMs);
  let first = windows.open();

  /** Reads the token and compares it with the last one applied, if any. */
  const read = async (): Promise<PollOutcome> => {
    const order = ++sent;
    const token = await changesClient.token();
    if (order < applied) return "initial";
    applied = order;
    // A baseline established after reads were already allowed through cannot
    // prove those reads include it, so callers reconcile without treating it
    // as a real token move.
    const outcome: PollOutcome =
      last === null
        ? first.bypassed()
          ? "reconcile"
          : "initial"
        : token !== last
          ? "changed"
          : "unchanged";
    first.done();
    last = token;
    return outcome;
  };

  const poll = () => {
    const baseline = first;
    void read()
      .then((outcome) => {
        if (outcome === "initial") return;
        for (const [onChange, { onUnchanged, onReconcile }] of [...listeners]) {
          if (outcome === "reconcile") (onReconcile ?? onChange)();
          else if (outcome === "changed") onChange();
          else onUnchanged?.();
        }
      })
      .catch(() => {
        if (last === null) baseline.done(true);
      });
  };

  return {
    [sampling]: windows,
    subscribe(onChange, onUnchanged, onReconcile) {
      listeners.set(onChange, { onUnchanged, onReconcile });
      if (listeners.size === 1) {
        poll();
        timer = window.setInterval(poll, everyMs);
      }
      return () => {
        listeners.delete(onChange);
        if (listeners.size === 0) {
          window.clearInterval(timer);
          last = null;
          applied = ++sent;
          first.done();
          first = windows.open();
        }
      };
    },
    async catchUp() {
      await read();
    },
  };
}

/** A process-local native change has no Workspace token of its own. */
export function watchConnectorDirectory(onChange: () => void): () => void {
  if (!("__TAURI_INTERNALS__" in window)) return () => {};
  let stopped = false;
  let unlisten: (() => void) | undefined;
  async function start() {
    const stop = await listen<unknown>(
      "workspace-read-changed",
      ({ payload }) => {
        if (!stopped && payload === "connector-directory") onChange();
      },
    );
    if (typeof stop !== "function") return;
    if (stopped) stop();
    else {
      unlisten = stop;
      // Catch a completion that arrived before registration answered.
      onChange();
    }
  }
  void start().catch(() => {});
  return () => {
    stopped = true;
    unlisten?.();
  };
}
