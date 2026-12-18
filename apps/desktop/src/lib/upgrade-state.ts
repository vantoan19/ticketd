import { useEffect, useState } from "react";
import {
  workspaceUpgradeClient,
  type WorkspaceUpgrade,
} from "@/lib/api/workspace-upgrade";
import { exitDuration } from "@/lib/motion-tokens";

/** An upgrade must last this long before its screen shows, so a quick one never flashes. */
const showAfterMs = 300;
/** How long a finished upgrade stays on screen so the second check can draw. */
const doneHoldMs = 600;

export type FailedUpgrade = Extract<WorkspaceUpgrade, { state: "failed" }>;
export type RunningUpgrade = Exclude<
  WorkspaceUpgrade,
  { state: "idle" | "failed" }
>;

export function isRunning(
  upgrade: WorkspaceUpgrade,
): upgrade is RunningUpgrade {
  return upgrade.state !== "idle" && upgrade.state !== "failed";
}

/**
 * The workspace's upgrade state at startup: subscribes first, then reads the
 * current state, keeping the highest revision since the two can arrive in either
 * order. `known` is true once that read has settled; a window that cannot read
 * it (no desktop host) simply has no upgrade.
 */
export function useWorkspaceUpgrade(): {
  upgrade: WorkspaceUpgrade | null;
  known: boolean;
} {
  const [upgrade, setUpgrade] = useState<WorkspaceUpgrade | null>(null);
  const [known, setKnown] = useState(false);
  useEffect(() => {
    let active = true;
    let unlisten = () => {};
    const apply = (next: WorkspaceUpgrade) => {
      if (active)
        setUpgrade((now) =>
          now && now.revision >= next.revision ? now : next,
        );
    };
    void (async () => {
      try {
        const stop = await workspaceUpgradeClient.listen(apply);
        if (active) unlisten = stop;
        else stop();
      } catch {
        // No event bridge: the state read below still answers.
      }
      try {
        apply(await workspaceUpgradeClient.state());
      } catch {
        // Unreadable means no upgrade is shown; the startup reads report real failures.
      }
      if (active) setKnown(true);
    })();
    return () => {
      active = false;
      unlisten();
    };
  }, []);
  return { upgrade, known };
}

/**
 * Whether the upgrade screen is up, and whether it is fading out. It shows once
 * an upgrade state has lasted 300 ms (or immediately when Frame 1 already opened
 * in Upgrade mode), and only a screen that showed fades when the upgrade is
 * done; a quick upgrade never shows it.
 */
export function useUpgradeScreen(
  upgrade: WorkspaceUpgrade | null,
  { immediate = false }: { immediate?: boolean } = {},
): {
  shown: boolean;
  leaving: boolean;
} {
  const state = upgrade?.state;
  const running = upgrade !== null && isRunning(upgrade) && state !== "done";
  const done = state === "done";
  const [shown, setShown] = useState(immediate);
  const [leaving, setLeaving] = useState(false);
  // Neither running nor finishing: whatever showed is over.
  if (!running && !done && (shown || leaving)) {
    setShown(false);
    setLeaving(false);
  }
  if (immediate && running && !shown) setShown(true);
  if (running && leaving) setLeaving(false);
  useEffect(() => {
    if (running && !shown) {
      if (immediate) return;
      const timer = setTimeout(() => setShown(true), showAfterMs);
      return () => clearTimeout(timer);
    }
    if (done && shown) {
      const fade = setTimeout(() => setLeaving(true), doneHoldMs);
      const gone = setTimeout(
        () => {
          setShown(false);
          setLeaving(false);
        },
        doneHoldMs + exitDuration() * 1000,
      );
      return () => {
        clearTimeout(fade);
        clearTimeout(gone);
      };
    }
  }, [running, done, shown, immediate]);
  return { shown, leaving };
}
