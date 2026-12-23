import { expect, test } from "vitest";
import { excerptAt, type PdfText } from "./pdf-excerpt";

const line = (text: string, top: number): PdfText => ({
  text,
  top,
  bottom: top + 150,
});
const page = [
  line("Delivery", 500),
  line("Retry automatically", 2000),
  line("after three failures.", 2200),
  line("Unrelated footer", 9500),
];

test("a region's context is the text of the lines it touches", () => {
  expect(excerptAt(page, { y: 2050, height: 250 })).toBe(
    "Retry automatically after three failures.",
  );
});

test("a region without text keeps no context, and long context is cut", () => {
  expect(excerptAt(page, { y: 5000, height: 100 })).toBe("");
  expect(excerptAt([line("é".repeat(900), 0)], { y: 0, height: 10 })).toBe(
    "é".repeat(600),
  );
});
