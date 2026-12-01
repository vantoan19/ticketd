import { useEffect, useEffectEvent } from "react";
import { matchesShortcut } from "@/lib/shortcuts";
import { overlays, typing } from "./use-command-keys";

/** The mouse's Back and Forward buttons, by `MouseEvent.button`. */
const MOUSE_BACK = 3;
const MOUSE_FORWARD = 4;

/**
 * Back and Forward by keyboard (Alt+← and Alt+→, ⌘[ and ⌘] on macOS) and by the
 * mouse's Back and Forward buttons. The keys stay with a text field or editor
 * that has focus, and nothing moves while a dialog, menu or the palette is open.
 */
export function useHistoryKeys(back: () => void, forward: () => void) {
  const goBack = useEffectEvent(back);
  const goForward = useEffectEvent(forward);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.keyCode === 229)
        return;
      const direction = matchesShortcut(event, "history-back")
        ? goBack
        : matchesShortcut(event, "history-forward")
          ? goForward
          : null;
      if (!direction) return;
      const target = event.target instanceof Element ? event.target : null;
      if (target?.closest(typing) || document.querySelector(overlays)) return;
      event.preventDefault();
      direction();
    };
    const onMouse = (event: MouseEvent) => {
      if (event.button !== MOUSE_BACK && event.button !== MOUSE_FORWARD) return;
      // The webview would otherwise navigate its own page history.
      event.preventDefault();
      if (event.type !== "mouseup" || document.querySelector(overlays)) return;
      if (event.button === MOUSE_BACK) goBack();
      else goForward();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mouseup", onMouse);
    window.addEventListener("auxclick", onMouse);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mouseup", onMouse);
      window.removeEventListener("auxclick", onMouse);
    };
  }, []);
}
