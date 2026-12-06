/** Every right-click menu's width (context-menu.css) and its window clearance. */
const MENU_WIDTH = 256;
const MENU_EDGE = 16;

/**
 * Radix opens a right-click menu at the pointer, flipping it left when it
 * does not fit on the right, but never slides it along the row. In a window
 * too narrow for the menu on either side of the pointer it would be cut off,
 * so the anchor moves in until the whole menu fits, as native menus do. Call
 * it from `onContextMenu`, before Radix reads `clientX` from the same event.
 */
export function keepMenuInWindow(event: { clientX: number }) {
  const { clientX } = event;
  const lastFit = window.innerWidth - MENU_EDGE - MENU_WIDTH;
  if (clientX <= lastFit || clientX - MENU_WIDTH >= MENU_EDGE) return;
  Object.defineProperty(event, "clientX", {
    value: Math.max(MENU_EDGE, lastFit),
  });
}
