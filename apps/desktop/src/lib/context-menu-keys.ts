import type { KeyboardEvent } from "react";

/**
 * For a record whose focus sits on a control inside it (a card's Open button, a
 * row's title button): Shift+F10 or the ContextMenu key there asks the record's
 * right-click menu to open under that control. `ContextMenuTarget` itself
 * answers only when the record element holds focus.
 */
export function openMenuFromInside(event: KeyboardEvent<HTMLElement>) {
  const isKey =
    event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
  if (!isKey || event.target === event.currentTarget) return;
  if (!(event.target instanceof HTMLElement)) return;
  // A text field or its own menu keeps the key.
  if (event.target.closest("input, textarea, [contenteditable='true']")) return;
  event.preventDefault();
  const box = event.target.getBoundingClientRect();
  event.currentTarget.dispatchEvent(
    new MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      clientX: box.left,
      clientY: box.bottom,
    }),
  );
}
