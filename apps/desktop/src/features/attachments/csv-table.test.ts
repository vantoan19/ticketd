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

test("the 500-column limit includes empty header cells", () => {
  const header = ",".repeat(498);
  expect(parseCsv(header)?.head).toHaveLength(499);
  expect(parseCsv(header + ",\r\n1,2")?.head).toHaveLength(500);
  expect(parseCsv(header + ",,")).toBeNull();
});

test("separator ties favor commas, then semicolons, even with quoted separators", () => {
  expect(parseCsv("\uFEFFa;b,c\td")?.head).toEqual(["a;b", "c\td"]);
  expect(parseCsv("a;b\tc")?.head).toEqual(["a", "b\tc"]);
  expect(parseCsv('"a,b";c')?.head).toEqual(["a,b;c"]);
  const commas = ",".repeat(501);
  expect(parseCsv(`"${commas}",b`)?.head).toEqual([commas, "b"]);
});

test("only trailing empty data cells can extend past column 500", () => {
  const row = "a,b\n" + ",".repeat(499) + '"one,\ntwo"';
  const table = parseCsv(row + ',""' + ",".repeat(11_999));
  expect(table?.head).toHaveLength(500);
  expect(table?.rows[0]).toHaveLength(12_500);
  expect(table?.rows[0]?.[499]).toBe("one,\ntwo");
  expect(parseCsv(row + ',""x')).toBeNull();
  expect(parseCsv(row + ',,"",value\n1,2')).toBeNull();
});

test("money and percent columns are numbers, and blanks do not decide", () => {
  const table = parseCsv("a,b,c,d\n$48,25.6%,,x\n,(1),,2\n")!;
  expect(numericColumns(table)).toEqual([true, true, false, false]);
});

test("long cells keep quoted separators, escaped quotes and embedded line breaks", () => {
  const text = "Résumé 📎 ".repeat(64);
  expect(
    parseCsv(`\uFEFFid;notes;state\r\n1;${text};ok\r\n2;"A;""B""\r\n${text}";`),
  ).toEqual({
    head: ["id", "notes", "state"],
    rows: [
      ["1", text, "ok"],
      ["2", `A;"B"\r\n${text}`, ""],
    ],
  });
});

test("a stray quote or a missing closing quote still shows the available text", () => {
  expect(parseCsv('a,b\n"one" two,x"y\n"three,four')).toEqual({
    head: ["a", "b"],
    rows: [["one two", 'x"y'], ["three,four"]],
  });
});
