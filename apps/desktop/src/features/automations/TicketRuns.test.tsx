// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import type { TicketRun } from "@/features/automations/client";
import { RunNavigation } from "@/features/automations/navigation";
import {
  RunNotices,
  TicketRunsSection,
} from "@/features/automations/TicketRuns";
import { useTicketRuns } from "@/features/automations/use-ticket-runs";
import { WorkspaceChangeProvider } from "@/lib/workspace-change";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const LIMIT = "The agent reached its limit of 40 turns before finishing.";
const ticketRun = (patch: Partial<TicketRun>): TicketRun => ({
  id: "run-1",
  automation_id: "automation-1",
  automation_name: "Triage new tickets",
  status: "completed",
  reason: null,
  needs_you: false,
  answer: null,
  automation_deleted: false,
  ticket: { id: "t-8", reference: "T-ZB8", title: "Login form flickers" },
  created_at: new Date().toISOString(),
  ...patch,
});
const FAILED = ticketRun({
  status: "needs_attention",
  reason: LIMIT,
  needs_you: true,
});

/** The fake Workspace's runs of the ticket, changed by the commands sent. */
let runs: TicketRun[] = [];
beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const { id } = (args ?? {}) as { id?: string };
    switch (command) {
      case "automation_run_list_for_ticket":
        return runs;
      case "automation_run_dismiss":
      case "automation_run_again":
        runs = runs.map((run) =>
          run.id === id
            ? {
                ...run,
                needs_you: false,
                answer:
                  command === "automation_run_again"
                    ? "ran_again"
                    : "dismissed",
              }
            : run,
        );
        return undefined;
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(cleanup);

/** What the ticket page shows of a ticket's runs: the notices, then the rail section. */
function Ticket() {
  const ticketRuns = useTicketRuns("T-ZB8", true);
  return (
    <>
      <RunNotices {...ticketRuns} />
      <TicketRunsSection runs={ticketRuns.runs} />
    </>
  );
}
const openRun = vi.fn();
const ticket = () =>
  render(
    <WorkspaceChangeProvider value={0}>
      <RunNavigation value={openRun}>
        <Ticket />
      </RunNavigation>
    </WorkspaceChangeProvider>,
  );

test("a ticket with no runs has no Runs section and no notice", async () => {
  runs = [];
  ticket();
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith("automation_run_list_for_ticket", {
      reference: "T-ZB8",
    }),
  );
  expect(screen.queryByRole("region")).toBeNull();
  expect(screen.queryByText("Runs")).toBeNull();
});

test("a step's run that stopped offers no Run again, which core refuses", async () => {
  runs = [{ ...FAILED, automation_id: "" }];
  ticket();

  const notice = await screen.findByRole("region", {
    name: "Triage new tickets needs attention",
  });
  expect(within(notice).getByRole("button", { name: "Open run" })).toBeTruthy();
  expect(
    within(notice).queryByRole("button", { name: "Run again" }),
  ).toBeNull();
});

test("the Runs section lists the ticket's runs with how each ended, and opens one", async () => {
  runs = [ticketRun({ id: "run-2" }), FAILED];
  ticket();

  const section = await screen.findByRole("region", { name: "Runs" });
  const rows = within(section).getAllByRole("button");
  expect(rows.map((row) => row.textContent)).toEqual([
    "Triage new ticketsCompletednow",
    "Triage new ticketsNeeds attentionnow",
  ]);
  fireEvent.click(rows[0]!);
  expect(openRun).toHaveBeenCalledWith("run-2");
});

test("a run that needs attention puts a notice on the ticket, and opening the run leaves it there", async () => {
  runs = [FAILED];
  ticket();

  const notice = await screen.findByRole("region", {
    name: "Triage new tickets needs attention",
  });
  expect(notice.textContent).toContain(LIMIT);
  const actions = notice.querySelector('[data-slot="alert-actions"]');
  expect(actions?.getAttribute("data-layout")).toBe("footer");
  expect(
    within(
      actions!.querySelector<HTMLElement>(
        '[data-slot="alert-actions-leading"]',
      )!,
    ).getByRole("button", { name: "Dismiss" }),
  ).toBeTruthy();
  expect(
    within(
      actions!.querySelector<HTMLElement>(
        '[data-slot="alert-actions-trailing"]',
      )!,
    )
      .getAllByRole("button")
      .map((btn) => btn.textContent),
  ).toEqual(["Open run", "Run again"]);
  fireEvent.click(within(notice).getByRole("button", { name: "Open run" }));
  expect(openRun).toHaveBeenCalledWith("run-1");
  expect(
    screen.getByRole("region", { name: "Triage new tickets needs attention" }),
  ).toBeTruthy();
});

test("a run whose Automation was deleted says so in its notice and cannot be run again", async () => {
  runs = [{ ...FAILED, automation_deleted: true }];
  ticket();

  const notice = await screen.findByRole("region", {
    name: "Triage new tickets needs attention",
  });
  expect(notice.textContent).toContain(`${LIMIT} Its Automation was deleted.`);
  expect(
    within(notice).queryByRole("button", { name: "Run again" }),
  ).toBeNull();
  expect(within(notice).getByRole("button", { name: "Dismiss" })).toBeTruthy();
});

test.each([
  ["Dismiss", "automation_run_dismiss", "dismissed"],
  ["Run again", "automation_run_again", "run again"],
])(
  "%s clears the notice and keeps the run in the section, saying how it was answered",
  async (name, command, how) => {
    runs = [FAILED];
    ticket();
    const notice = await screen.findByRole("region", {
      name: "Triage new tickets needs attention",
    });

    fireEvent.click(within(notice).getByRole("button", { name }));

    await waitFor(() =>
      expect(
        screen.queryByRole("region", {
          name: "Triage new tickets needs attention",
        }),
      ).toBeNull(),
    );
    expect(invoke).toHaveBeenCalledWith(command, {
      id: "run-1",
      ...(command === "automation_run_again" && {
        requestId: expect.any(String),
      }),
    });
    expect(
      within(screen.getByRole("region", { name: "Runs" })).getByRole("button")
        .textContent,
    ).toBe(`Triage new ticketsNeeds attention · ${how}now`);
  },
);

test("a reviewed run from a ticket replays its save even when checking saved runs fails", async () => {
  runs = [FAILED];
  const receipt = {
    id: "call-1",
    connector: "linear",
    tool: "create_comment",
    target: "MOR-119",
    confirmed: true,
    link: null,
  };
  const again = {
    ...ticketRun({ id: "run-2" }),
    started_at: new Date().toISOString(),
    ended_at: new Date().toISOString(),
    definition: {
      name: FAILED.automation_name,
      trigger: { kind: "by_hand" },
      conditions: [],
      steps: [],
    },
    steps: [],
  };
  let requestId: string | undefined;
  let readFailed = false;
  let unfinished = true;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const input = (args ?? {}) as { requestId?: string; reviewed?: unknown };
    switch (command) {
      case "automation_run_list_for_ticket":
        if (readFailed) throw new Error("synthetic saved runs read failure");
        return runs;
      case "automation_run_again":
        if (!input.reviewed) return { connector_effects: [receipt] };
        if (unfinished) {
          unfinished = false;
          throw {
            code: "automation_unfinished",
            message: "synthetic bridge diagnostic",
          };
        }
        if (requestId === input.requestId) {
          readFailed = false;
          return again;
        }
        runs = [again, ...runs.map((item) => ({ ...item, needs_you: false }))];
        requestId = input.requestId;
        readFailed = true;
        throw { code: "failed", message: "synthetic lost reply" };
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });

  ticket();
  fireEvent.click(await screen.findByRole("button", { name: "Run again" }));
  const review = await screen.findByRole("dialog", {
    name: "Run “Triage new tickets” again?",
  });
  expect(within(review).getByText("1 change made")).toBeTruthy();
  const confirm = within(review).getByRole("button", { name: "Run again" });
  await waitFor(() => expect(confirm.hasAttribute("aria-busy")).toBe(false));
  fireEvent.click(confirm);

  await within(review).findByText(/finish setting it up/i);
  await waitFor(() => expect(confirm.hasAttribute("aria-busy")).toBe(false));
  expect(runs).toHaveLength(1);
  fireEvent.click(confirm);
  await within(review).findByText(/result couldn't be confirmed/i);
  await waitFor(() => expect(confirm.hasAttribute("aria-busy")).toBe(false));
  expect(runs[0]?.status).toBe("completed");
  fireEvent.click(confirm);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(runs.map(({ id }) => id)).toEqual(["run-2", "run-1"]);
});

test("each notice says when its run started, and past two the rest fold into one line", async () => {
  const minutesAgo = (minutes: number) =>
    new Date(Date.now() - minutes * 60_000).toISOString();
  runs = [
    { ...FAILED, id: "run-3", created_at: minutesAgo(5) },
    { ...FAILED, id: "run-2", created_at: minutesAgo(12) },
    { ...FAILED, id: "run-1", created_at: minutesAgo(30) },
  ];
  ticket();

  const notices = () =>
    screen.queryAllByRole("region", {
      name: "Triage new tickets needs attention",
    });
  await waitFor(() => expect(notices()).toHaveLength(2));
  expect(
    notices().map(
      (notice) => notice.querySelector("[data-slot=alert-title]")?.textContent,
    ),
  ).toEqual([
    "Triage new tickets needs attention · 5m",
    "Triage new tickets needs attention · 12m",
  ]);

  fireEvent.click(
    screen.getByRole("button", {
      name: "Show 1 more run that needs attention",
    }),
  );
  expect(notices()).toHaveLength(3);
});

test("a failed read of the ticket's runs stops showing once a later read works", async () => {
  runs = [];
  vi.mocked(invoke).mockRejectedValueOnce(new Error("the workspace is busy"));
  const page = (version: number) => (
    <WorkspaceChangeProvider value={version}>
      <Ticket />
    </WorkspaceChangeProvider>
  );
  const view = render(page(0));
  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load this ticket's Automation runs",
  );

  // The Workspace changes, the runs are read again, and this time it works.
  view.rerender(page(1));

  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});
