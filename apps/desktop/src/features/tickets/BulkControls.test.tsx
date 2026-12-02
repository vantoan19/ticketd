// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { MotionProvider } from "@/components/ui/motion";
import { TestReads } from "@/lib/workspace-reads/testing";
import { BulkControls } from "./BulkControls";
import type { BulkEdit } from "./useBulkEdit";

afterEach(cleanup);

function renderBulk(overrides: Partial<BulkEdit> = {}) {
  const bulk = {
    selection: ["T-KQ1", "T-KQ2"],
    pending: false,
    failure: null,
    notice: null,
    retry: vi.fn(),
    clearSelection: vi.fn(),
    selectAll: vi.fn(),
    toggle: vi.fn(),
    applyStatus: vi.fn(),
    applyOrganization: vi.fn(),
    ...overrides,
  } as unknown as BulkEdit;
  render(
    <TestReads>
      <MotionProvider>
        <BulkControls
          bulk={bulk}
          visible={[]}
          total={2}
          matchingReferences={() => Promise.resolve([])}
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
