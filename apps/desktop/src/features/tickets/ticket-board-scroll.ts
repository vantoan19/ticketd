import type { BoardScroll } from "./tickets-place";

const bodyOf = (board: HTMLElement, status: string) =>
  board.querySelector<HTMLElement>(
    `[data-board-status="${status}"] .board-column-body`,
  );

/** How far the Board is scrolled: across, and each column's own. */
export function readBoardScroll(board: HTMLElement): BoardScroll {
  const columns: Record<string, number> = {};
  for (const column of board.querySelectorAll<HTMLElement>(
    "[data-board-status]",
  )) {
    const status = column.dataset.boardStatus!;
    const top = bodyOf(board, status)?.scrollTop;
    if (top) columns[status] = top;
  }
  return { left: board.scrollLeft, columns };
}

/** Scroll the Board back to where it was, resetting columns saved at zero. */
export function applyBoardScroll(board: HTMLElement, scroll: BoardScroll) {
  board.scrollLeft = scroll.left;
  for (const column of board.querySelectorAll<HTMLElement>(
    "[data-board-status]",
  )) {
    const status = column.dataset.boardStatus!;
    const body = bodyOf(board, status);
    if (body) body.scrollTop = scroll.columns[status] ?? 0;
  }
}
