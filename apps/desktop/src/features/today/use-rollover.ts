import { useEffect, useState, type FocusEvent } from "react";
import type { TodayList } from "@/lib/api/today";

function writesText(element: EventTarget | null) {
  return (
    element instanceof HTMLElement &&
    Boolean(element.closest('textarea, input, [contenteditable="true"]'))
  );
}

export function useRollover(
  value: TodayList | undefined,
  retry: () => Promise<void>,
) {
  const [editing, setEditing] = useState(false);
  const [list, setList] = useState(value);
  if (value && value !== list && (!editing || list?.day === value.day)) {
    setList(value);
  }
  useEffect(() => {
    const refresh = () => void retry();
    const onVisible = () => {
      if (document.visibilityState === "visible") refresh();
    };
    const delay = value?.next_read_ms;
    const deadline = delay ? Date.now() + delay : Infinity;
    const timer = delay ? window.setTimeout(refresh, delay) : undefined;
    // A WebView timer can pause during sleep even though the wall clock advances.
    const wakeCheck = delay
      ? window.setInterval(() => {
          if (Date.now() < deadline) return;
          window.clearInterval(wakeCheck);
          window.clearTimeout(timer);
          refresh();
        }, 30_000)
      : undefined;
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearTimeout(timer);
      window.clearInterval(wakeCheck);
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [value, retry]);

  return {
    list,
    onFocusCapture: (event: FocusEvent) => setEditing(writesText(event.target)),
    onBlurCapture: (event: FocusEvent) =>
      setEditing(writesText(event.relatedTarget)),
  };
}
