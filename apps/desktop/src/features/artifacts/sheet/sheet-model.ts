import { numericColumns, parseCsv } from "@/features/attachments/csv-table";
import type { Spreadsheet } from "@/lib/api/artifact-viewers";
import type { ViewerPlace } from "../viewer-place";

export type SheetData = {
  /** The workbook's own ID; a text table has none. */
  id?: number;
  name: string;
  /** Every row from the file's first, each as wide as its last value. */
  rows: string[][];
  truncated: boolean;
  drawings: boolean;
};

/** A cell by row and column, both from zero. */
export type Cell = { row: number; column: number };

export type Selection = {
  /** Where a range started. */
  anchor: Cell;
  /** The cell the keys move. */
  focus: Cell;
};

/** A grid shorter or narrower than this is padded with empty cells. */
const MIN_ROWS = 18;
const MIN_COLUMNS = 4;

/** The sheets of what the bridge read; a text file is one sheet named after it. */
export function sheetsOf(
  content: Exclude<Spreadsheet, { kind: "unreadable" }>,
  filename: string,
): SheetData[] | null {
  if (content.kind === "workbook") return content.sheets;
  const table = parseCsv(content.text);
  if (!table) return null;
  return [
    {
      name: filename.replace(/\.[^.]+$/, ""),
      rows: [table.head, ...table.rows],
      truncated: false,
      drawings: false,
    },
  ];
}

export function gridSize({ rows }: SheetData) {
  let width = 0;
  for (const row of rows) width = Math.max(width, row.length);
  return {
    rows: Math.max(rows.length, MIN_ROWS),
    columns: Math.max(width, MIN_COLUMNS),
  };
}

/** The columns whose values under the header are numbers, so they line up right. */
export function numberColumns(sheet: SheetData, columns: number) {
  const [head = [], ...rows] = sheet.rows;
  return numericColumns({
    head: Array.from({ length: columns }, (_, column) => head[column] ?? ""),
    rows,
  });
}

/** `0` is A, `26` is AA. */
export function columnName(column: number) {
  let name = "";
  for (let n = column + 1; n > 0; n = Math.floor((n - 1) / 26))
    name = String.fromCharCode(65 + ((n - 1) % 26)) + name;
  return name;
}

export const cellName = ({ row, column }: Cell) =>
  `${columnName(column)}${row + 1}`;

function parseCell(text: string): Cell | null {
  const match = /^([A-Z]{1,3})([1-9]\d{0,6})$/.exec(text);
  if (!match) return null;
  let column = 0;
  for (const letter of match[1]!)
    column = column * 26 + letter.charCodeAt(0) - 64;
  return { row: Number(match[2]) - 1, column: column - 1 };
}

export function bounds({ anchor, focus }: Selection) {
  return {
    top: Math.min(anchor.row, focus.row),
    bottom: Math.max(anchor.row, focus.row),
    left: Math.min(anchor.column, focus.column),
    right: Math.max(anchor.column, focus.column),
  };
}

/** `D3`, or `D2:D4` from its top left to its bottom right. */
export function rangeName(selection: Selection) {
  const { top, bottom, left, right } = bounds(selection);
  const from = cellName({ row: top, column: left });
  const to = cellName({ row: bottom, column: right });
  return from === to ? from : `${from}:${to}`;
}

export const START: Selection = {
  anchor: { row: 0, column: 0 },
  focus: { row: 0, column: 0 },
};

/**
 * Where an entry opens: exactly its sheet and range, or the start with why not.
 * Another place is never shown in its stead without saying so.
 */
export function enter(
  sheets: readonly SheetData[],
  entry: ViewerPlace | undefined,
): { sheet: number; selection: Selection; notice: string | null } {
  if (entry?.kind !== "range")
    return { sheet: 0, selection: START, notice: null };
  const sheet = sheets.findIndex((each) => each.name === entry.sheet);
  if (sheet < 0)
    return {
      sheet: 0,
      selection: START,
      notice: `This version has no sheet “${entry.sheet}”. Showing the start.`,
    };
  const [first = "", second = first] = entry.range.split(":");
  const anchor = parseCell(first);
  const focus = parseCell(second);
  const size = gridSize(sheets[sheet]!);
  const inside = (cell: Cell | null): cell is Cell =>
    cell !== null && cell.row < size.rows && cell.column < size.columns;
  if (!inside(anchor) || !inside(focus))
    return {
      sheet,
      selection: START,
      notice: `${entry.range} is not in this sheet. Showing the start.`,
    };
  return { sheet, selection: { anchor, focus }, notice: null };
}
