import { expect, it } from "vitest";
import { dayLabel } from "@/lib/format";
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
    "en-GB",
  );
  expect([...headings]).toEqual([
    ["b", { label: "Yesterday", count: 1 }],
    ["c", { label: "Tuesday 22 December", count: 2 }],
  ]);
});

it("names the year of a day in another year", () => {
  const now = new Date(2027, 0, 5, 12).getTime();
  const then = new Date(2026, 11, 22, 9).toISOString();
  expect(dayLabel(then, now, "en-GB")).toContain("2026");
});
