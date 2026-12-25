import { expect, test } from "vitest";
import { columnName, enter, rangeName, sheetsOf } from "./sheet-model";

const sheets = sheetsOf(
  { kind: "text", text: "Print,Sales\nHigh tide,864\n" },
  "Order totals.csv",
)!;

test("a text table is one sheet named after its file", () => {
  expect(sheets.map((sheet) => [sheet.name, sheet.rows.length])).toEqual([
    ["Order totals", 2],
  ]);
});

test.each([
  ["A", 0],
  ["Z", 25],
  ["AA", 26],
  ["AAA", 702],
])("column %s", (name, column) => expect(columnName(column)).toBe(name));

test("an entry opens exactly its range", () => {
  const opened = enter(sheets, {
    kind: "range",
    sheet: "Order totals",
    range: "B2:B4",
  });
  expect([rangeName(opened.selection), opened.notice]).toEqual(["B2:B4", null]);
});

test.each([
  ["Orders", "B2", "This version has no sheet “Orders”. Showing the start."],
  ["Order totals", "Z9", "Z9 is not in this sheet. Showing the start."],
])(
  "an entry that is not there says so and shows the start",
  (sheet, range, notice) => {
    const opened = enter(sheets, { kind: "range", sheet, range });
    expect([rangeName(opened.selection), opened.notice]).toEqual([
      "A1",
      notice,
    ]);
  },
);
