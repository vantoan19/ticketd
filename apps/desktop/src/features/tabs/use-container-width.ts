import { useCallback, useLayoutEffect, useRef, useState } from "react";

/**
 * Tracks a layout container's pixel width synchronously and via ResizeObserver.
 * Used by main objects (Chat, Ticket, Plan) for the 480px Details rule and
 * Tabs panel width clamping. A hidden container measures 0 and keeps its last
 * width, so its page is not laid out again for being hidden and shown.
 */
export function useContainerWidth<T extends HTMLElement = HTMLDivElement>() {
  const ref = useRef<T | null>(null);
  const [element, setElement] = useState<T | null>(null);
  const [width, setWidth] = useState(0);

  const connect = useCallback((node: T | null) => {
    ref.current = node;
    setElement(node);
    if (node) {
      const measured = Math.round(
        node.clientWidth || node.getBoundingClientRect().width,
      );
      if (measured > 0) setWidth(measured);
    }
  }, []);

  useLayoutEffect(() => {
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const measured = Math.round(entry?.contentRect.width ?? 0);
      if (measured > 0) setWidth(measured);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [element]);

  return { ref, element, width, connect };
}
