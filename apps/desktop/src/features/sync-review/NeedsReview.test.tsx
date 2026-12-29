// @vitest-environment jsdom

import { act, cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, test, vi } from "vitest";
import { preloadAllLazyViews } from "@/app/lazy-view";
import { syncReview, type ConflictSummary } from "@/lib/sync-review-api";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TicketList } from "@/features/tickets/TicketList";
import type { Ticket } from "@/lib/api/client";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { renderWithReads as render } from "@/test/render-with-reads";
import { NeedsReviewNotice } from "./NeedsReviewNotice";

vi.mock("@/lib/sync-review-api", () => ({
  syncReview: {
    conflicts: vi.fn(),
    conflict: vi.fn(() => new Promise(() => {})),
  },
}));

const conflict: ConflictSummary = {
  kind: "ticket",
  id: "guid-12",
  reference: "T-KQ12",
  title: "Rate-limit failed login attempts",
  fields: ["status", "body"],
  detected_at: "2026-11-11T18:41:00Z",
  read: false,
};

beforeAll(async () => {
  await preloadAllLazyViews();
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("a record changed on two desktops says so and opens the comparison", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([conflict]);
  render(<NeedsReviewNotice kind="ticket" id="guid-12" />);
  const notice = await screen.findByRole("region", { name: "Needs review" });
  expect(notice.textContent).toContain(
    "Status and Description were changed on two desktops. This desktop’s version is shown until you choose.",
  );
  const actions = notice.querySelector('[data-slot="alert-actions"]');
  expect(actions?.getAttribute("data-layout")).toBe("footer");
  expect(
    actions?.querySelector('[data-slot="alert-actions-leading"]'),
  ).toBeNull();
  const reviewButton = actions?.querySelector<HTMLElement>(
    '[data-slot="alert-actions-trailing"]',
  );
  expect(reviewButton?.textContent).toBe("Review changes");
  expect(
    screen.getByRole("button", { name: "Review changes" }).dataset.variant,
  ).toBe("paper");
  fireEvent.click(screen.getByRole("button", { name: "Review changes" }));
  expect(screen.getByRole("dialog", { name: "Review changes" })).toBeTruthy();
  expect(syncReview.conflict).toHaveBeenCalledWith({
    kind: "ticket",
    id: "guid-12",
  });
});

test("a record without a conflict shows no notice, also when sync cannot be read", async () => {
  vi.mocked(syncReview.conflicts).mockRejectedValue(new Error("no sync"));
  render(<NeedsReviewNotice kind="document" id="guid-12" />);
  await vi.waitFor(() => expect(syncReview.conflicts).toHaveBeenCalled());
  expect(screen.queryByRole("region")).toBeNull();
});

const ticket = (id: string, reference: string): Ticket => ({
  id,
  trashed: false,
  reference,
  title: reference,
  status: "Todo",
  body: "",
  tags: [],
  project_id: null,
  plan_id: null,
  availability: "Ready",
  parent: null,
  children: [],
  duplicate_of: null,
  duplicates: [],
  prerequisites: [],
});

test("a ticket row says Needs review in place of its readiness", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([conflict]);
  render(
    <TestReads>
      <TicketList
        tickets={[ticket("guid-12", "T-KQ12"), ticket("guid-13", "T-KQ13")]}
        selected={null}
        onOpen={vi.fn()}
        bulkSelection={[]}
        onToggle={vi.fn()}
        selectable
        scope={{ showPlan: false, showProject: false, plans: [], projects: [] }}
      />
    </TestReads>,
  );
  const label = await screen.findByText("Needs review");
  const row = label.closest("li");
  expect(row?.textContent).toContain("T-KQ12");
  expect(row?.textContent).not.toContain("Ready");
  expect(screen.getAllByText("Needs review")).toHaveLength(1);
  expect(screen.queryByText("Ready")).toBeNull();
});

test("conflicts that cannot be read again keep the notice that was showing", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([conflict]);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <NeedsReviewNotice kind="ticket" id="guid-12" />
    </TestReads>,
  );
  await screen.findByRole("region", { name: "Needs review" });
  vi.mocked(syncReview.conflicts).mockRejectedValue(new Error("busy"));
  await act(async () => signal.change());
  expect(syncReview.conflicts).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("region", { name: "Needs review" })).toBeTruthy();
});

test("a comparison stays open when its conflict leaves the list", async () => {
  vi.mocked(syncReview.conflicts).mockResolvedValue([conflict]);
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <NeedsReviewNotice kind="ticket" id="guid-12" />
    </TestReads>,
  );
  fireEvent.click(
    await screen.findByRole("button", { name: "Review changes" }),
  );
  // The comparison shares the notice's list, and has seen the conflict on it.
  expect(syncReview.conflicts).toHaveBeenCalledTimes(1);
  vi.mocked(syncReview.conflicts).mockResolvedValue([]);
  await act(async () => signal.change());
  expect((await screen.findByRole("status")).textContent).toContain(
    "A newer change settled this",
  );
  expect(screen.queryByRole("region", { name: "Needs review" })).toBeNull();
  expect(screen.getByRole("dialog", { name: "Review changes" })).toBeTruthy();
});
