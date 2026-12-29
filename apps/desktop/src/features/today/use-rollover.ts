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
    const timer = value?.next_read_ms
      ? window.setTimeout(refresh, value.next_read_ms)
      : undefined;
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearTimeout(timer);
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
