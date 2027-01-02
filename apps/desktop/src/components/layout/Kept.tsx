import {
  createContext,
  useCallback,
  useContext,
  useDeferredValue,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { OutOfSight } from "@/lib/back-layers";
import {
  KeptVisitContext,
  PageLeaveContext,
  type PageLeaveSubscribe,
} from "@/components/ui/page-leave";

const PageShown = createContext(true);

/** What only a page on show runs, such as a playing video: it is back in the page's first frame. */
export function WhileShown({ children }: { children: ReactNode }) {
  return useContext(PageShown) && children;
}

/**
 * A page that stays mounted while another is on show. Hidden, it keeps its last render: the
 * app hands it new callbacks on every change of place, and it would draw all its rows again
 * for nobody. It hears that it was hidden just after the frame that hid it, so a switch waits
 * only for the page it shows. Shown again before that, it hears nothing: it never left.
 */
export function Kept({
  shown,
  inUse = false,
  asLeft = false,
  children,
}: {
  shown: boolean;
  /** Every change reaches it at once: its dialog is open over another page, or it hides itself. */
  inUse?: boolean;
  /** Shown again, it is first seen as it was left; what changed meanwhile follows that frame. */
  asLeft?: boolean;
  children: ReactNode;
}) {
  const settled = useDeferredValue(shown);
  const [last, setLast] = useState({ shown, inUse, children, visit: 0 });
  if (
    ((shown && (settled || !asLeft)) ||
      inUse ||
      last.inUse ||
      (!settled && last.shown)) &&
    (last.children !== children || last.shown !== shown || last.inUse !== inUse)
  ) {
    const returning = !last.shown && shown;
    setLast({
      shown,
      inUse,
      children,
      visit: returning ? last.visit + 1 : last.visit,
    });
  }

  const parentLeave = useContext(PageLeaveContext);
  const listeners = useRef(new Set<() => void>());
  const subscribe = useCallback<PageLeaveSubscribe>(
    (listener) => {
      listeners.current.add(listener);
      const unsubParent = parentLeave?.(listener);
      return () => {
        listeners.current.delete(listener);
        unsubParent?.();
      };
    },
    [parentLeave],
  );
  const wasShown = useRef(shown);
  useLayoutEffect(() => {
    if (wasShown.current && !shown) {
      for (const listener of [...listeners.current]) listener();
    }
    wasShown.current = shown;
  }, [shown]);

  return (
    <PageLeaveContext value={subscribe}>
      <KeptVisitContext value={last.visit}>
        <OutOfSight when={!shown}>
          <PageShown value={shown || settled}>{last.children}</PageShown>
        </OutOfSight>
      </KeptVisitContext>
    </PageLeaveContext>
  );
}
