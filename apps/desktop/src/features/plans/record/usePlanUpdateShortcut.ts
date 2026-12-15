import { useEffect, useEffectEvent } from "react";
import { matchesShortcut } from "@/lib/shortcuts";

const typing =
  "input, textarea, select, [contenteditable]:not([contenteditable=false])";
const overlays = [
  "[role=dialog]",
  "[role=alertdialog]",
  "[role=menu]",
  "[role=listbox]",
  "[data-slot=popover-content]",
]
  .map(
    (selector) =>
      `${selector}:not([data-state="closed"], [data-state="closed"] *)`,
  )
  .join(", ");

/**
 * `R` writes a Plan update: a window listener while `active`. App's own ticket
 * handler owns the key on a ticket row, so targets inside one are left alone, as
 * are fields, repeats, composition and keys another handler already took.
 */
export function usePlanUpdateShortcut(active: boolean, open: () => void) {
  const write = useEffectEvent(open);
  useEffect(() => {
    if (!active) return;
    const onKey = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.repeat ||
        event.isComposing ||
        event.keyCode === 229 ||
        !matchesShortcut(event, "ticket-update")
      )
        return;
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest(typing) || target?.closest("[data-ticket-reference]"))
        return;
      if (document.querySelector(overlays)) return;
      event.preventDefault();
      write();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active]);
}
