import { useEffect, useState } from "react";
import { loadPreferences, setPreference } from "@/lib/preferences";

const tall = () => window.innerHeight >= 1000;

/**
 * A long sidebar group shows its first rows (three, or five in a window 1,000px
 * high or more), the one that is open, and a row that shows the rest. Whether
 * the group is open is kept on this computer.
 */
export function useFoldedRows(group: string) {
  const [limit, setLimit] = useState(() => (tall() ? 5 : 3));
  const [open, setOpen] = useState(
    () => loadPreferences().sidebarGroups[group] ?? false,
  );
  useEffect(() => {
    const measure = () => setLimit(tall() ? 5 : 3);
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, []);
  const toggle = () => {
    setOpen(!open);
    setPreference("sidebarGroups", {
      ...loadPreferences().sidebarGroups,
      [group]: !open,
    });
  };
  return { limit, open, toggle };
}

/**
 * Sorts by the last time each entry was opened, most recent first; the rest
 * keep their order. The times are read once, so rows do not move under the
 * pointer while the app is in use.
 */
export function useRecentFirst() {
  const [opened] = useState(() => loadPreferences().sidebarOpened);
  return <T extends { id: string }>(items: T[]) =>
    [...items].sort((a, b) => (opened[b.id] ?? 0) - (opened[a.id] ?? 0));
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
  return { setBody, more };
}
