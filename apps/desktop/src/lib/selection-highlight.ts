/**
 * Keeps a text selection visible while a menu holds focus. WebKit collapses the
 * document selection when focus moves into the right-click menu, so the
 * selection menu snapshots the range and paints it with the CSS Custom
 * Highlight API (`::highlight(ctx-selection)`, context-menu.css). Where
 * `CSS.highlights` is missing nothing is painted and the actions still use the
 * captured text.
 */
export const SELECTION_HIGHLIGHT = "ctx-selection";

function registry(): HighlightRegistry | null {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  return css?.highlights && typeof Highlight === "function"
    ? css.highlights
    : null;
}

/** Copies the document's current selection ranges; empty when nothing is selected. */
export function snapshotSelection(): Range[] {
  const selection = window.getSelection();
  if (!selection || selection.isCollapsed) return [];
  const ranges: Range[] = [];
  for (let i = 0; i < selection.rangeCount; i++)
    ranges.push(selection.getRangeAt(i).cloneRange());
  return ranges;
}

/** Paints the ranges as the selection highlight. */
export function paintSelection(ranges: Range[]) {
  const highlights = registry();
  if (!highlights || ranges.length === 0) return;
  highlights.set(SELECTION_HIGHLIGHT, new Highlight(...ranges));
}

/** Removes the painted highlight. */
export function clearSelectionPaint() {
  registry()?.delete(SELECTION_HIGHLIGHT);
}

/**
 * Puts the ranges back as the document selection when the click that closed the
 * menu left none (Escape, or a choice), so the person's selection is as it was.
 */
export function restoreSelection(ranges: Range[]) {
  const selection = window.getSelection();
  if (!selection || !selection.isCollapsed) return;
  const live = ranges.filter((range) => range.startContainer.isConnected);
  if (live.length === 0) return;
  selection.removeAllRanges();
  for (const range of live) selection.addRange(range);
}
