import { expect, test } from "vitest";
import { parseCsv } from "./csv-table";

test("the table is as wide as its longest row", () => {
  expect(parseCsv("a,b\n1,2,3\n4,5,,\n")).toEqual({
    head: ["a", "b", ""],
    rows: [
      ["1", "2", "3"],
      ["4", "5", "", ""],
    ],
  });
});
