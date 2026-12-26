import { expect, test } from "vitest";
import type { FileLocator } from "@/lib/api/discussions";
import { placeQuote } from "./place-label";

const page = { page: 2, x: 0, y: 0, width: 10, height: 10 };

test.each<[string, FileLocator, string | undefined]>([
  [
    "a page without words",
    { kind: "pdf_region", ...page, excerpt: "" },
    "Page 2",
  ],
  [
    "words on a page",
    { kind: "pdf_region", ...page, excerpt: "Total" },
    "“Total”",
  ],
  ["a slide", { kind: "slide", number: 3, id: 9, title: "Results" }, "Slide 3"],
  [
    "cells",
    { kind: "cells", sheet_id: 1, sheet: "Orders", range: "B5" },
    "Orders · B5",
  ],
  ["a time", { kind: "time", start_ms: 1000, end_ms: 4000 }, "0:01 – 0:04"],
  ["a whole File", { kind: "whole" }, undefined],
])("%s is quoted only for the words found there", (_name, locator, text) => {
  expect(placeQuote(locator).text).toBe(text);
});
