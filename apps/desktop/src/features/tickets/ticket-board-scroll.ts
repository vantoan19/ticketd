import type { BoardScroll } from "./tickets-place";

const bodyOf = (board: HTMLElement, status: string) =>
  board.querySelector<HTMLElement>(
    `[data-board-status="${status}"] .board-column-body`,
  );

/** True while a column has no usable cards yet (initial/failed load or incomplete saved extent). */
export function isBoardColumnUnavailable(
  column: {
    tickets: readonly unknown[];
    total: number | null;
    loading: boolean;
    error: string;
  },
  savedLimit?: number,
): boolean {
  if (!column.loading && !column.error) return false;
  if (column.total === null) return true;
  if (savedLimit && column.tickets.length < savedLimit) return true;
  return false;
}

/** How far the Board is scrolled: across, and each column's own. */
export function readBoardScroll(
  board: HTMLElement,
  previous?: Readonly<Record<string, number>>,
  unavailable?: ReadonlySet<string>,
): BoardScroll {
  const columns: Record<string, number> = {};
  for (const column of board.querySelectorAll<HTMLElement>(
    "[data-board-status]",
  )) {
    const status = column.dataset.boardStatus!;
    const body = bodyOf(board, status);
    const top =
      !body || unavailable?.has(status) ? previous?.[status] : body.scrollTop;
    if (top) columns[status] = top;
  }
  return { left: board.scrollLeft, columns };
}

/** Scroll the Board back to where it was, resetting columns saved at zero. */
export function applyBoardScroll(
  board: HTMLElement,
  scroll: BoardScroll,
  unavailable?: ReadonlySet<string>,
) {
  board.scrollLeft = scroll.left;
  for (const column of board.querySelectorAll<HTMLElement>(
    "[data-board-status]",
  )) {
    const status = column.dataset.boardStatus!;
    if (unavailable?.has(status)) continue;
    const body = bodyOf(board, status);
    if (body) body.scrollTop = scroll.columns[status] ?? 0;
  }
}
