import { expect, test } from "vitest";
import { numericColumns, parseCsv } from "./csv-table";

test("the table is as wide as its longest row", () => {
  expect(parseCsv("a,b\n1,2,3\n4,5,,\n")).toEqual({
    head: ["a", "b", ""],
    rows: [
      ["1", "2", "3"],
      ["4", "5", "", ""],
    ],
  });
});

test("money and percent columns are numbers, and blanks do not decide", () => {
  const table = parseCsv("a,b,c,d\n$48,25.6%,,x\n,(1),,2\n")!;
  expect(numericColumns(table)).toEqual([true, true, false, false]);
});
