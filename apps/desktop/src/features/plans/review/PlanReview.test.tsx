// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { renderWithReads } from "@/test/render-with-reads";
import { PlanReviewCard } from "./PlanReviewCard";
import { PlanReviewDialog } from "./PlanReviewDialog";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

const report = {
  id: "report-1",
  update_id: "update-1",
  brief: "Reminders arrive once on macOS and Linux.",
  written_at: "2026-12-29T09:00:00Z",
  agent: "Folio",
  tickets: [
    {
      id: "1",
      reference: "T-1",
      visit: "v1",
      closed_by: "Iris",
    },
  ],
  version: ["723be4a"],
  current: true,
};

const review = {
  plan_id: "plan-1",
  once: true,
  agent: "folio",
  can_choose: false,
  open: [],
  done: 1,
  report,
  accepted: null,
  changed: null,
};

/** The core: accepting and undoing change what the next read answers. */
function core(first: object) {
  let current = first;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "plan_review") return current;
    if (command === "change_plan_review") {
      const { change } = args as { change: { kind: string } };
      current =
        change.kind === "accept"
          ? {
              ...review,
              accepted: {
                id: "fact-1",
                report: "report-1",
                accepted_at: "2026-12-29T10:00:00Z",
                version: ["723be4a"],
              },
            }
          : first;
      return current;
    }
    if (command === "list_agents") return [];
    return null;
  });
}

const changes = () =>
  vi
    .mocked(invoke)
    .mock.calls.filter(([command]) => command === "change_plan_review")
    .map(([, args]) => (args as { change: unknown }).change);

const card = () =>
  renderWithReads(
    <StatusLineRegion>
      <PlanReviewCard planId="plan-1" />
    </StatusLineRegion>,
  );

test("accepting a report records that report, and Undo takes it back", async () => {
  core(review);
  const user = userEvent.setup();
  card();
  expect(await screen.findByText("Iris checked and closed T-1")).toBeTruthy();

  await user.click(screen.getByRole("button", { name: /Accept the result/ }));
  expect(await screen.findByRole("region", { name: "Accepted" })).toBeTruthy();

  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(
    await screen.findByRole("region", { name: "Ready for review" }),
  ).toBeTruthy();
  expect(changes()).toEqual([
    { kind: "accept", report: "report-1" },
    { kind: "undo", fact: "fact-1" },
  ]);
});

test("a report that no longer covers the Plan cannot be accepted", async () => {
  core({ ...review, report: { ...report, current: false } });
  card();
  expect(
    await screen.findByRole("region", { name: "The report is out of date" }),
  ).toBeTruthy();
  expect(
    screen.queryByRole("button", { name: /Accept the result/ }),
  ).toBeNull();
});

test("a Plan reviewed once with no report can go back to ticket by ticket", async () => {
  core({ ...review, report: null });
  const user = userEvent.setup();
  card();
  await user.click(
    await screen.findByRole("button", { name: "Review ticket by ticket" }),
  );
  await waitFor(() =>
    expect(changes()).toEqual([
      { kind: "choose", once: false, agent: "folio" },
    ]),
  );
});

test("a Plan reviewed ticket by ticket shows no card", async () => {
  core({ ...review, once: false, report: null });
  card();
  await waitFor(() => expect(invoke).toHaveBeenCalled());
  expect(screen.queryByRole("region")).toBeNull();
});

test("once at the end cannot be picked while a report cannot start", async () => {
  core({ ...review, once: false, agent: null, report: null });
  renderWithReads(
    <PlanReviewDialog planId="plan-1" open onOpenChange={() => {}} />,
  );
  const once = await screen.findByRole("radio", { name: /Once, at the end/ });
  expect(once).toHaveProperty("disabled", true);
});
