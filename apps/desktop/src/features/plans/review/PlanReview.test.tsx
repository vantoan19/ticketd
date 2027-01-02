// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { MainObjectAttachmentOpenerContext } from "@/features/tabs/main-object-tabs-context";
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
  newer_work: false,
  points: [],
  not_tried: [],
  asked: null,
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
  request: null,
  writing: null,
  starts_here: true,
};

/** The core: accepting and undoing change what the next read answers. */
function core(first: object) {
  let current = first;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "plan_review") return current;
    if (command === "change_plan_review") {
      const { change } = args as { change: { kind: string } };
      current =
        change.kind === "ask"
          ? {
              ...review,
              request: {
                id: "ask-1",
                words: "Use the region's separator",
                reference: "T-2",
                asked_at: "2026-12-29T10:00:00Z",
              },
            }
          : change.kind === "accept"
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
    if (command === "plan_change_route")
      return { step: "Triage", agent: "Tess", starts_by_itself: true };
    if (command === "workflow_setup") return { ticket_types: [] };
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
      <PlanReviewCard
        planId="plan-1"
        members={[{ reference: "T-1", title: "Reminders", status: "Done" }]}
        spec={null}
        onOpen={() => {}}
      />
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

test("the review that came with the Plan stands before its own read answers", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  renderWithReads(
    <StatusLineRegion>
      <PlanReviewCard
        planId="plan-1"
        first={review}
        members={[{ reference: "T-1", title: "Reminders", status: "Done" }]}
        spec={null}
        onOpen={() => {}}
      />
    </StatusLineRegion>,
  );
  expect(screen.getByRole("region", { name: "Ready for review" })).toBeTruthy();
});

test("a Plan reviewed ticket by ticket shows no card", async () => {
  core({ ...review, once: false, report: null });
  card();
  await waitFor(() => expect(invoke).toHaveBeenCalled());
  expect(screen.queryByRole("region")).toBeNull();
});

test("your words become work, you see who gets it, and one Undo takes it back", async () => {
  core(review);
  const user = userEvent.setup();
  card();

  await user.click(
    await screen.findByRole("button", { name: /Ask for a change/ }),
  );
  await user.type(
    screen.getByRole("textbox", { name: "What should change" }),
    "Use the region's separator",
  );
  expect(
    await screen.findByText("Goes to Triage, where Tess starts by itself"),
  ).toBeTruthy();
  await user.click(screen.getByRole("button", { name: /Ask for a change/ }));

  expect(
    await screen.findByRole("region", { name: "Change requested" }),
  ).toBeTruthy();
  await user.click(await screen.findByRole("button", { name: "Undo" }));
  expect(changes()).toEqual([
    {
      kind: "ask",
      report: "report-1",
      words: "Use the region's separator",
      target: { kind: "new", ticket_type: null },
    },
    { kind: "undo", fact: "ask-1" },
  ]);
});

test("once at the end cannot be picked while a report cannot start", async () => {
  core({ ...review, once: false, agent: null, report: null });
  renderWithReads(
    <PlanReviewDialog planId="plan-1" open onOpenChange={() => {}} />,
  );
  const once = await screen.findByRole("radio", { name: /Once, at the end/ });
  expect(once).toHaveProperty("disabled", true);
});

test("a File shown as proof opens beside the report, compared", async () => {
  core({
    ...review,
    report: {
      ...report,
      points: [
        {
          met: "met",
          asked: "Keep line breaks",
          proof: "Before and now",
          file: "file-1",
        },
      ],
    },
  });
  const answer = vi.mocked(invoke).getMockImplementation()!;
  const file = {
    id: "file-1",
    display_name: "export.csv",
    original_filename: "export.csv",
    size_bytes: 42,
    kind: "local_snapshot",
    locator: "file-1/bytes/export.csv",
  };
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === "inspect_attachment" ? file : answer(command, args),
  );
  const open = vi.fn();
  const user = userEvent.setup();
  renderWithReads(
    <MainObjectAttachmentOpenerContext value={open}>
      <StatusLineRegion>
        <PlanReviewCard
          planId="plan-1"
          members={[]}
          spec={null}
          onOpen={() => {}}
        />
      </StatusLineRegion>
    </MainObjectAttachmentOpenerContext>,
  );
  await user.click(
    await screen.findByRole("button", { name: /Before and now/ }),
  );
  await waitFor(() =>
    expect(open).toHaveBeenCalledWith(
      expect.objectContaining({ id: "file-1" }),
      { compare: true },
    ),
  );
});

test("a half-written request is still there when the card comes back", async () => {
  core(review);
  const user = userEvent.setup();
  const first = card();
  await user.click(
    await screen.findByRole("button", { name: /Ask for a change/ }),
  );
  await user.type(
    screen.getByRole("textbox", { name: "What should change" }),
    "Use the region's",
  );

  // Another pane layout, or a proof opened over the Plan: the card mounts anew.
  first.unmount();
  card();
  expect(
    await screen.findByRole("textbox", { name: "What should change" }),
  ).toHaveProperty("value", "Use the region's");

  await user.click(screen.getByRole("button", { name: /Cancel/ }));
  expect(
    screen.queryByRole("textbox", { name: "What should change" }),
  ).toBeNull();
  expect(localStorage.length).toBe(0);
});
