import { useCallback, useLayoutEffect, useRef, useState } from "react";

/**
 * Tracks a layout container's pixel width synchronously and via ResizeObserver.
 * Used by main objects (Chat, Ticket, Plan) for the 480px Details rule and
 * Tabs panel width clamping.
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
      setWidth(measured);
    }
  }, []);

  useLayoutEffect(() => {
    if (!element) return;
    const sync = (next?: number) => {
      const measured = Math.round(
        next || element.clientWidth || element.getBoundingClientRect().width,
      );
      setWidth((previous) => (previous === measured ? previous : measured));
    };
    sync();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      sync(entry?.contentRect.width);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [element]);

  return { ref, element, width, connect };
}
