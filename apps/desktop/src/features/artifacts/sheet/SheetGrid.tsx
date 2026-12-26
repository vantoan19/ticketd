import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type KeyboardEvent,
} from "react";
import { Tooltip } from "@/components/ui/tooltip";
import {
  bounds,
  cellName,
  columnName,
  gridSize,
  numberColumns,
  type Cell,
  type Selection,
  type SheetData,
} from "./sheet-model";

/** A longer cell may be cut, and says itself in full on hover. */
const LONG_CELL = 40;
/** A row's height in pixels, as `sheet.css` draws it. */
const ROW = 33;
/** A sheet longer than this draws only the rows near the view. */
const DRAW_ALL = 200;
/** Rows drawn above and below the view of a long sheet. */
const NEAR = 30;

export function SheetGrid({
  sheet,
  selection,
  onSelect,
}: {
  sheet: SheetData;
  selection: Selection;
  onSelect: (selection: Selection) => void;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const size = gridSize(sheet);
  const numeric = numberColumns(sheet, size.columns);
  const long = size.rows > DRAW_ALL;
  const [view, setView] = useState({ top: 0, height: 0 });
  const [rowHeader, setRowHeader] = useState(0);
  const moved = useRef(false);
  const revealed = useRef(false);
  const { focus } = selection;
  const range = bounds(selection);

  useLayoutEffect(() => {
    const box = scroller.current;
    if (!box) return;
    const measure = () => {
      setRowHeader(box.querySelector("thead th")?.clientWidth ?? 0);
      if (long) setView({ top: box.scrollTop, height: box.clientHeight });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    if (long) box.addEventListener("scroll", measure, { passive: true });
    return () => {
      observer.disconnect();
      box.removeEventListener("scroll", measure);
    };
  }, [long, sheet]);

  // The focused cell of a long sheet may not be drawn yet: bring its row near first.
  useLayoutEffect(() => {
    const box = scroller.current;
    if (!box || !long) return;
    const top = focus.row * ROW;
    if (top < box.scrollTop || top + ROW * 2 > box.scrollTop + box.clientHeight)
      box.scrollTop = Math.max(0, top - box.clientHeight / 2);
  }, [focus.row, long, sheet]);

  // A place a comment leads to is in view when the sheet opens; focus stays where it was.
  useEffect(() => {
    if (revealed.current) return;
    const cells = [selection.focus, selection.anchor].map((each) =>
      scroller.current?.querySelector<HTMLElement>(
        `[data-cell="${cellName(each)}"]`,
      ),
    );
    if (cells.some((cell) => !cell)) return;
    revealed.current = true;
    for (const cell of cells)
      cell?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  });

  useEffect(() => {
    if (!moved.current) return;
    const cell = scroller.current?.querySelector<HTMLElement>(
      `[data-cell="${cellName(focus)}"]`,
    );
    if (!cell) return;
    moved.current = false;
    cell.focus({ preventScroll: true });
    cell.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  const first = long ? Math.max(1, Math.floor(view.top / ROW) - NEAR) : 1;
  const last = long
    ? Math.min(size.rows, Math.ceil((view.top + view.height) / ROW) + NEAR)
    : size.rows;
  // The header row stays in view, so it is always drawn.
  const drawn = [
    0,
    ...Array.from({ length: Math.max(0, last - first) }, (_, i) => first + i),
  ];

  function select(cell: Cell, extend: boolean) {
    const next = {
      row: Math.min(size.rows - 1, Math.max(0, cell.row)),
      column: Math.min(size.columns - 1, Math.max(0, cell.column)),
    };
    moved.current = true;
    onSelect({ anchor: extend ? selection.anchor : next, focus: next });
  }

  function keys(event: KeyboardEvent) {
    const page = Math.max(
      1,
      Math.floor((scroller.current?.clientHeight ?? 0) / ROW) - 2,
    );
    const edge = event.metaKey || event.ctrlKey;
    const { row, column } = focus;
    const next: Cell | null =
      event.key === "ArrowUp"
        ? { row: edge ? 0 : row - 1, column }
        : event.key === "ArrowDown"
          ? { row: edge ? size.rows : row + 1, column }
          : event.key === "ArrowLeft"
            ? { row, column: edge ? 0 : column - 1 }
            : event.key === "ArrowRight"
              ? { row, column: edge ? size.columns : column + 1 }
              : event.key === "Home"
                ? { row: edge ? 0 : row, column: 0 }
                : event.key === "End"
                  ? { row: edge ? size.rows : row, column: size.columns }
                  : event.key === "PageUp"
                    ? { row: row - page, column }
                    : event.key === "PageDown"
                      ? { row: row + page, column }
                      : null;
    if (!next || event.altKey) return;
    event.preventDefault();
    select(next, event.shiftKey);
  }

  const spacer = (rows: number) =>
    rows > 0 && (
      <tr aria-hidden="true" className="sheet-spacer">
        <td colSpan={size.columns + 1} style={{ height: rows * ROW }} />
      </tr>
    );

  return (
    <div
      ref={scroller}
      className="sheet-scroll q-scroll"
      onScroll={(event) => {
        const box = event.currentTarget;
        box.toggleAttribute(
          "data-scrolled",
          box.scrollTop > 0 || box.scrollLeft > 0,
        );
      }}
      style={{ "--sheet-row-header": `${rowHeader}px` } as CSSProperties}
    >
      <table
        role="grid"
        aria-label={sheet.name}
        aria-rowcount={size.rows + 1}
        aria-colcount={size.columns + 1}
        aria-multiselectable="true"
        data-long={long || undefined}
      >
        <thead>
          <tr aria-rowindex={1}>
            <th aria-label="Row" />
            {Array.from({ length: size.columns }, (_, column) => (
              <th key={column} scope="col">
                {columnName(column)}
              </th>
            ))}
          </tr>
        </thead>
        <tbody onKeyDown={keys}>
          {drawn.map((row, index) => (
            <SheetRow
              key={row}
              gap={spacer(row - (drawn[index - 1] ?? -1) - 1)}
            >
              <tr aria-rowindex={row + 2}>
                <th scope="row">{row + 1}</th>
                {Array.from({ length: size.columns }, (_, column) => {
                  const cell = { row, column };
                  const value = sheet.rows[row]?.[column] ?? "";
                  const focused = focus.row === row && focus.column === column;
                  const selected =
                    row >= range.top &&
                    row <= range.bottom &&
                    column >= range.left &&
                    column <= range.right;
                  return (
                    <td
                      key={column}
                      role="gridcell"
                      data-cell={cellName(cell)}
                      data-num={(column > 0 && numeric[column]) || undefined}
                      data-marked={focused || undefined}
                      aria-selected={selected}
                      aria-label={
                        value ? `${cellName(cell)}, ${value}` : cellName(cell)
                      }
                      tabIndex={focused ? 0 : -1}
                      onClick={(event) => select(cell, event.shiftKey)}
                    >
                      <div>
                        {value.length > LONG_CELL ? (
                          <Tooltip content={value}>
                            <span>{value}</span>
                          </Tooltip>
                        ) : (
                          <span>{value}</span>
                        )}
                      </div>
                    </td>
                  );
                })}
              </tr>
            </SheetRow>
          ))}
          {spacer(size.rows - 1 - (drawn.at(-1) ?? 0))}
        </tbody>
      </table>
    </div>
  );
}

/** A row and the space of the undrawn rows before it. */
function SheetRow({ gap, children }: { gap: ReactNode; children: ReactNode }) {
  return (
    <>
      {gap}
      {children}
    </>
  );
}
