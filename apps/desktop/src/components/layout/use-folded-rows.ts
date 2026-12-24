import { useEffect, useState } from "react";

const tall = () => window.innerHeight >= 1000;

/**
 * A long sidebar group shows its first rows (three, or five in a window 1,000px
 * high or more), the one that is open, and a row that shows the rest.
 */
export function useFoldedRows() {
  const [limit, setLimit] = useState(() => (tall() ? 5 : 3));
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const measure = () => setLimit(tall() ? 5 : 3);
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);
  return { limit, open, toggle: () => setOpen((value) => !value) };
}

/** Whether a scrolling column has rows below what it shows. */
export function useMoreBelow() {
  const [body, setBody] = useState<HTMLElement | null>(null);
  const [more, setMore] = useState(false);
  useEffect(() => {
    if (!body) return;
    const measure = () =>
      setMore(body.scrollHeight - body.scrollTop - body.clientHeight > 1);
    measure();
    body.addEventListener("scroll", measure, { passive: true });
    // jsdom has no ResizeObserver.
    const size =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    size?.observe(body);
    for (const child of body.children) size?.observe(child);
    return () => {
      body.removeEventListener("scroll", measure);
      size?.disconnect();
    };
  }, [body]);
  return { ref: setBody, more };
}
