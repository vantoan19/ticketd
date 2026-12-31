import { useEffect, useState } from "react";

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
  return { setBody, more };
}
