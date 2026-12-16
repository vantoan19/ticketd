import { useEffect, useEffectEvent, useRef, useState } from "react";
import type { PreloadableView } from "./lazy-view";

function isSettled(view: PreloadableView): boolean {
  return view.isLoaded() || Boolean(view.hasFailed?.());
}

/**
 * Holds the outgoing destination snapshot while an unloaded lazy
 * destination's module chunks load, avoiding a blank Suspense pane on the
 * first visit. Already-loaded destinations switch synchronously.
 */
export function usePreparedView<T>(
  target: T,
  destinationKey: string,
  viewsFor: (destination: T) => readonly PreloadableView[],
  snapshotKey: string = destinationKey,
): T {
  const [shown, setShown] = useState<{
    destinationKey: string;
    snapshotKey: string;
    value: T;
  }>({ destinationKey, snapshotKey, value: target });
  const required = viewsFor(target);
  const targetReady = required.every(isSettled);
  if (targetReady && shown.snapshotKey !== snapshotKey) {
    setShown({ destinationKey, snapshotKey, value: target });
  }

  const latest = useRef({ destinationKey, snapshotKey, value: target });
  const syncLatest = useEffectEvent(() => {
    latest.current = { destinationKey, snapshotKey, value: target };
  });
  const startPreload = useEffectEvent(() => viewsFor(target));
  const requestRef = useRef(0);

  useEffect(() => {
    syncLatest();
  });

  useEffect(() => {
    if (targetReady) {
      requestRef.current += 1;
      return;
    }
    const requestId = ++requestRef.current;
    let active = true;
    const views = startPreload();
    void Promise.allSettled(views.map((view) => view.preload())).then(() => {
      if (!active || requestRef.current !== requestId) return;
      setShown(latest.current);
    });
    return () => {
      active = false;
    };
  }, [destinationKey, targetReady]);

  return targetReady
    ? target
    : shown.destinationKey === destinationKey
      ? target
      : shown.value;
}
