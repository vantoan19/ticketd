import { useContext, useEffect, useState, type ReactNode } from "react";
import { KeptSettlingContext } from "@/components/ui/page-leave";
import { ReadsContext } from "./reads-context";
import { HiddenContext } from "./visibility-context";

const RETURN_SETTLE_TIMEOUT_MS = 2000;

/**
 * Marks a subtree that is mounted but not shown. Reads below it make no calls
 * and keep their last value, then catch up once when it is shown again.
 */
export function Visibility({
  hidden,
  children,
}: {
  hidden: boolean;
  children: ReactNode;
}) {
  const outer = useContext(HiddenContext);
  const reads = useContext(ReadsContext);
  const effectiveHidden = outer || hidden;
  const [wasHidden, setWasHidden] = useState(effectiveHidden);
  const [settling, setSettling] = useState(false);

  if (wasHidden !== effectiveHidden) {
    setWasHidden(effectiveHidden);
    if (wasHidden && !effectiveHidden && reads !== null) {
      setSettling(true);
    } else if (effectiveHidden && settling) {
      setSettling(false);
    }
  }

  useEffect(() => {
    if (!settling || effectiveHidden || !reads) return;
    const isSettled = () =>
      reads.client.isFetching({ predicate: (query) => query.isActive() }) === 0;
    if (isSettled()) {
      const frame = requestAnimationFrame(() => setSettling(false));
      return () => cancelAnimationFrame(frame);
    }
    let active = true;
    let queued = false;
    const unsubscribe = reads.client.getQueryCache().subscribe(() => {
      if (queued || !isSettled()) return;
      queued = true;
      // Defer clearing settling until after any child render that triggered the cache notification.
      queueMicrotask(() => {
        queued = false;
        if (active && isSettled()) setSettling(false);
      });
    });
    const timer = window.setTimeout(
      () => setSettling(false),
      RETURN_SETTLE_TIMEOUT_MS,
    );
    return () => {
      active = false;
      unsubscribe();
      window.clearTimeout(timer);
    };
  }, [settling, effectiveHidden, reads]);

  return (
    <HiddenContext.Provider value={effectiveHidden}>
      <KeptSettlingContext value={settling}>{children}</KeptSettlingContext>
    </HiddenContext.Provider>
  );
}
