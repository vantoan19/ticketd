// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TodayWorking } from "./TodayWorking";
import type { TodayWorkRow } from "./today-working-model";

afterEach(cleanup);

const now = Date.parse("2026-12-29T09:30:00Z");

function workRow(number: number): TodayWorkRow {
  const time = new Date(now - number * 60_000).toISOString();
  return {
    kind: "elsewhere",
    key: `work-${number}`,
    title: `Print job ${number}`,
    agent: "Designer",
    since: time,
    lastWord: time,
    tickets: new Set([`T-${number}`]),
  };
}

test.each([
  [7, 7],
  [8, 5],
])(
  "preserves the visible workers when a list of %i gets new work",
  (initial, shown) => {
    const original = Array.from({ length: initial }, (_, index) =>
      workRow(index + 1),
    );
    const work = (rows: TodayWorkRow[]) => (
      <TodayWorking rows={rows} now={now} disabled={false} />
    );
    const view = render(work(original), { wrapper: TestReads });
    const list = within(screen.getByRole("list", { name: "Working now" }));
    const visibleBefore = list.getAllByRole("listitem");
    expect(visibleBefore).toHaveLength(shown);

    view.rerender(work([workRow(0), ...original]));

    expect(list.getByText("Print job 0")).toBeTruthy();
    expect(list.getAllByRole("listitem")).toHaveLength(shown + 1);
    expect(visibleBefore.every((row) => row.isConnected)).toBe(true);
    if (initial > shown) {
      fireEvent.click(
        screen.getByRole("button", { name: "Show 3 more at work" }),
      );
      expect(list.getAllByRole("listitem")).toHaveLength(initial + 1);
    }
  },
);

test("reveals remaining workers when the list shrinks and keeps them visible", () => {
  const original = Array.from({ length: 8 }, (_, index) => workRow(index));
  const work = (rows: TodayWorkRow[]) => (
    <TodayWorking rows={rows} now={now} disabled={false} />
  );
  const view = render(work(original), { wrapper: TestReads });
  const list = within(screen.getByRole("list", { name: "Working now" }));
  expect(list.getAllByRole("listitem")).toHaveLength(5);

  view.rerender(work(original.slice(5)));
  expect(list.getAllByRole("listitem")).toHaveLength(3);
  expect(screen.queryByText(/more at work/)).toBeNull();

  view.rerender(work(original));
  expect(list.getAllByRole("listitem")).toHaveLength(8);
});
