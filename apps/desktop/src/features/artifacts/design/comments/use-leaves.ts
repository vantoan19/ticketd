/** A notice that leaves by itself, but not under the pointer or the focus. */
import { useEffect, useEffectEvent, useState } from "react";

const STAYS_MS = 8_000;

export function useLeaves(shown: object | null | undefined, leave: () => void) {
  // Which notice somebody is at: the next one starts its own time.
  const [held, setHeld] = useState<object | null>(null);
  const gone = useEffectEvent(leave);
  const waits = !!shown && held !== shown;
  useEffect(() => {
    if (!waits) return;
    const timer = setTimeout(() => gone(), STAYS_MS);
    return () => clearTimeout(timer);
  }, [shown, waits]);
  const hold = () => setHeld(shown ?? null);
  const release = () => setHeld(null);
  return {
    onPointerEnter: hold,
    onPointerLeave: release,
    onFocus: hold,
    onBlur: release,
  };
}
