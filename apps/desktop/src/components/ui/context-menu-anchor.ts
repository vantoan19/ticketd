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

/**
 * Where a menu opened from the keyboard sits against its record. Radix pins a
 * right-click menu's top edge to the anchor and only shifts it along the
 * window, so under a record near the bottom it would slide up over the row.
 * Below the row is the first choice; when the menu does not fit there it goes
 * above (its bottom edge on the row's top, the same gap as below); when it fits
 * neither way it takes the side with more room, capped to it so it scrolls.
 *
 * `y` is the anchor's clientY (the menu's top edge); `maxHeight` is set only
 * when the menu must be shorter than it is.
 */
export function placeBesideRow(
  row: { top: number; bottom: number },
  menuHeight: number,
  windowHeight: number,
): { y: number; maxHeight?: number } {
  const below = windowHeight - MENU_EDGE - row.bottom;
  const above = row.top - MENU_EDGE;
  if (menuHeight <= below) return { y: row.bottom };
  if (menuHeight <= above) return { y: row.top - menuHeight };
  if (below >= above) return { y: row.bottom, maxHeight: Math.max(0, below) };
  return { y: row.top - above, maxHeight: Math.max(0, above) };
}
