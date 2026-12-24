import { expect, it } from "vitest";
import { dayHeadings } from "./update-days";

it("starts a heading where the day changes, with that day's count", () => {
  const now = new Date(2026, 11, 24, 12).getTime();
  const at = (day: number) => new Date(2026, 11, day, 9).toISOString();
  const headings = dayHeadings(
    [
      { id: "a", reported_at: at(24) },
      { id: "b", reported_at: at(23) },
      { id: "c", reported_at: at(22) },
      { id: "d", reported_at: at(22) },
    ],
    now,
  );
  expect([...headings]).toEqual([
    ["b", { label: "Yesterday", count: 1 }],
    ["c", { label: "Tuesday 22 December", count: 2 }],
  ]);
});
