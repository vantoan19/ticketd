// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import type { Ticket } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { BulkControls } from "./BulkControls";
import type { BulkEdit } from "./useBulkEdit";

afterEach(cleanup);

function makeBulk(overrides: Partial<BulkEdit> = {}): BulkEdit {
  return {
    selection: ["T-KQ1", "T-KQ2"],
    pending: false,
    failure: null,
    notice: "",
    bindView: vi.fn(),
    isCurrentView: () => true,
    retry: vi.fn(),
    clearSelection: vi.fn(),
    selectAll: vi.fn(),
    captureSelectionGuard: () => () => true,
    reset: vi.fn(),
    toggle: vi.fn(),
    applyStatus: vi.fn(),
    applyOrganization: vi.fn(),
    ...overrides,
  };
}

function renderBulk(
  overrides: Partial<BulkEdit> = {},
  props: Partial<{
    visible: Ticket[];
    total: number;
    matchingReferences: () => Promise<string[]>;
  }> = {},
) {
  const bulk = makeBulk(overrides);
  render(
    <TestReads>
      <MotionProvider>
        <BulkControls
          bulk={bulk}
          visible={props.visible ?? []}
          total={props.total ?? 2}
          matchingReferences={
            props.matchingReferences ?? (() => Promise.resolve([]))
          }
          projects={[]}
          plans={[]}
        />
      </MotionProvider>
    </TestReads>,
  );
  return bulk;
}

test("places selection count, bulk actions separated by hairline dividers, and Clear selection at the far right", () => {
  const bulk = renderBulk();
  const region = screen.getByRole("region", { name: "Bulk edit" });
  expect(within(region).getByText("2 selected")).toBeTruthy();

  const clear = within(region).getByRole("button", { name: "Clear selection" });
  expect(clear.getAttribute("data-size")).toBe("icon-compact");
  expect(clear.getAttribute("aria-keyshortcuts")).toBe("Escape");

  const status = within(region).getByRole("button", {
    name: "Status of selected tickets",
  });
  expect(status.getAttribute("data-size")).toBe("compact-responsive");

  const bar = clear.parentElement!;
  expect(bar.lastElementChild).toBe(clear);
  // Hairline dividers separate count from actions and actions from the exit control.
  expect(bar.querySelectorAll('[data-slot="bar-divider"]')).toHaveLength(2);

  fireEvent.click(clear);
  expect(bulk.clearSelection).toHaveBeenCalledTimes(1);
});

const visibleTicket: Ticket = {
  id: "1",
  trashed: false,
  reference: "T-KQ1",
  title: "One",
  status: "Todo",
  body: "",
  tags: [],
  updated_at: "2026-11-01T00:00:00Z",
  plan_id: null,
  project_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  prerequisites: [],
};

test("Select all matching ignores a late answer after the selection guard expires", async () => {
  let resolveMatching: (refs: string[]) => void = () => {};
  let current = true;
  const selectAll = vi.fn();
  renderBulk(
    {
      selection: ["T-KQ1"],
      selectAll,
      captureSelectionGuard: () => () => current,
    },
    {
      visible: [visibleTicket],
      total: 3,
      matchingReferences: () =>
        new Promise((resolve) => {
          resolveMatching = resolve;
        }),
    },
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "More selected ticket actions" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Select all 3 matching" }),
  );
  current = false;
  await act(async () => {
    resolveMatching(["T-KQ1", "T-KQ2", "T-KQ3"]);
    await Promise.resolve();
  });
  expect(selectAll).not.toHaveBeenCalled();

  fireEvent.keyDown(
    screen.getByRole("button", { name: "More selected ticket actions" }),
    { key: "Enter" },
  );
  const retryItem = await screen.findByRole("menuitem", {
    name: "Select all 3 matching",
  });
  expect(retryItem.getAttribute("aria-disabled")).not.toBe("true");
});

test("Select all matching skips status error when its guard expired after rejection", async () => {
  let rejectMatching: (reason?: unknown) => void = () => {};
  let current = true;
  renderBulk(
    {
      selection: ["T-KQ1"],
      captureSelectionGuard: () => () => current,
    },
    {
      visible: [visibleTicket],
      total: 3,
      matchingReferences: () =>
        new Promise((_, reject) => {
          rejectMatching = reject;
        }),
    },
  );

  fireEvent.keyDown(
    screen.getByRole("button", { name: "More selected ticket actions" }),
    { key: "Enter" },
  );
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Select all 3 matching" }),
  );
  current = false;
  await act(async () => {
    rejectMatching(new Error("offline"));
    await Promise.resolve();
  });
  expect(
    screen.queryByText(/Couldn't select every matching ticket/),
  ).toBeNull();
});
