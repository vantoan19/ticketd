/**
 * The page that a person holds takes every key before ticketd's own shortcuts
 * see it. App imports this module first thing: capture listeners on the window
 * run in the order they were added.
 */
export const pageKeys = new WeakMap<
  EventTarget,
  (event: KeyboardEvent) => void
>();

function forward(event: KeyboardEvent) {
  const take = event.target && pageKeys.get(event.target);
  if (!take) return;
  event.stopImmediatePropagation();
  take(event);
}

window.addEventListener("keydown", forward, true);
window.addEventListener("keyup", forward, true);
