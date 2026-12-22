// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { setPreference } from "@/lib/preferences";
import { Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { StatusLineRegion } from "@/components/ui/status-line";
import { PlanList } from "./PlanList";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  cleanup();
  localStorage.clear();
  bridge.invoke.mockReset();
});

const counts = {
  total: 6,
  todo: 2,
  in_progress: 0,
  in_review: 0,
  done: 3,
  canceled: 1,
  duplicate: 0,
};

function plansPage(
  archived: boolean,
  plans: {
    id: string;
    name: string;
    archived: boolean;
    purpose: string;
  }[] = [],
  props: Partial<Parameters<typeof PlanList>[0]> = {},
  signal = fakeChangeSignal(),
  hidden = false,
) {
  return (
    <TestReads signal={signal}>
      <Visibility hidden={hidden}>
        <StatusLineRegion>
          <PlanList
            plans={plans}
            archived={archived}
            onOpen={() => {}}
            onArchivedChange={() => {}}
            refresh={async () => {}}
            {...props}
          />
        </StatusLineRegion>
      </Visibility>
    </TestReads>
  );
}

function list(...args: Parameters<typeof plansPage>) {
  return render(plansPage(...args));
}

test("an empty Plans list explains itself and leaves New Plan to the header", () => {
  list(false);
  expect(screen.getByText("No Plans yet")).toBeTruthy();
  expect(
    screen.getByText("A Plan groups the tickets that ship together."),
  ).toBeTruthy();
  // P9 action rule: the header already holds the one way to fill the page.
  expect(screen.getAllByRole("button", { name: /New Plan/ })).toHaveLength(1);
});

test("an empty archive says what lands there", () => {
  list(true);
  expect(screen.getByText("No archived Plans")).toBeTruthy();
  expect(screen.getByText("Plans you archive wait here.")).toBeTruthy();
});

test("Active and Archived are one segmented choice on the Plans page", () => {
  const change = vi.fn();
  list(false, [], { onArchivedChange: change });
  fireEvent.click(screen.getByRole("radio", { name: "Archived" }));
  expect(change).toHaveBeenCalledWith(true);
});

const launch = {
  id: "p",
  name: "Launch",
  archived: false,
  purpose: "Ship on time",
};

const memberChangedAt = "2026-02-01T00:00:00Z";
const summary = {
  ready: 0,
  blocked: 0,
  wrap_up: false,
  updated_at: memberChangedAt,
  latest_activity_at: memberChangedAt,
};
test("a Plan row shows progress and nonzero status words instead of its purpose", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_plan")
      return {
        plan: launch,
        counts: { ...counts, todo: 1, in_review: 1 },
        work_summary: { ...summary, ready: 1 },
        members: [],
      };
    return null;
  });
  const open = vi.fn();
  list(false, [launch], { onOpen: open });
  const rows = await screen.findByRole("list", { name: "Active Plans" });
  expect(await within(rows).findByText("3 of 5")).toBeTruthy();
  expect(within(rows).getByText("1 in review · 1 ready")).toBeTruthy();
  expect(within(rows).queryByText(launch.purpose)).toBeNull();
  const row = within(rows).getByRole("button", {
    name: "Open Plan Launch",
    description: /Needs attention.*1 in review · 1 ready/i,
  });
  expect(row.textContent?.trim()).toBe("Open plan");
  const footer = row.closest('[data-slot="card-footer"]');
  expect(footer?.querySelector("time")).toMatchObject({
    dateTime: memberChangedAt,
    tabIndex: 0,
  });
  fireEvent.click(row);
  expect(open).toHaveBeenCalledWith(launch.id);
});

test("New Plan names the Plan in a dialog, then opens it", async () => {
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "create_plan"
      ? { id: "new", name: "Docs", archived: false, purpose: "" }
      : null,
  );
  const open = vi.fn();
  list(false, [], { onOpen: open });
  fireEvent.click(screen.getByRole("button", { name: /New Plan/ }));
  const dialog = await screen.findByRole("dialog", { name: "New Plan" });
  const create = within(dialog).getByRole("button", { name: "Create Plan" });
  expect((create as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(within(dialog).getByLabelText("Name"), {
    target: { value: "Docs" },
  });
  fireEvent.click(create);
  await waitFor(() => expect(open).toHaveBeenCalledWith("new"));
  expect(bridge.invoke).toHaveBeenCalledWith("create_plan", { name: "Docs" });
});

test("arrow keys move between Plan cards and Enter opens the focused Plan", async () => {
  const docs = { ...launch, id: "docs", name: "Docs" };
  bridge.invoke.mockImplementation(
    async (command: string, args: { id: string }) =>
      command === "show_plan"
        ? { plan: args.id === launch.id ? launch : docs, counts, members: [] }
        : null,
  );
  const open = vi.fn();
  const user = userEvent.setup();
  list(false, [launch, docs], { onOpen: open });
  const first = await screen.findByRole("button", { name: "Open Plan Launch" });
  const second = screen.getByRole("button", { name: "Open Plan Docs" });

  first.focus();
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(second);
  await user.keyboard("{ArrowDown}{ArrowUp}");
  expect(document.activeElement).toBe(first);
  expect(open).not.toHaveBeenCalled();
  await user.keyboard("{ArrowDown}{Enter}");
  expect(open.mock.calls).toEqual([[docs.id]]);
});

test("reactivating an archived Plan says so and offers Undo", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_plan")
      return {
        plan: { ...launch, archived: true },
        members: [],
        counts: { ...counts, done: 0, todo: 2, canceled: 0 },
      };
    return null;
  });
  const onOpen = vi.fn();
  list(true, [{ ...launch, archived: true }], { onOpen });
  const archived = await screen.findByRole("list", { name: "Archived Plans" });
  expect(within(archived).getByText("2 left open")).toBeTruthy();
  const open = within(archived).getByRole("button", {
    name: "Open Plan Launch",
  });
  open.focus();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Reactivate Launch" }));
  });
  expect(onOpen).not.toHaveBeenCalled();
  expect(screen.getByRole("status").textContent).toContain(
    "Reactivated Launch",
  );
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  });
  expect(bridge.invoke).toHaveBeenCalledWith("change_plan", {
    id: "p",
    name: null,
    archived: false,
  });
  expect(bridge.invoke).toHaveBeenCalledWith("change_plan", {
    id: "p",
    name: null,
    archived: true,
  });
});

const emptyCounts = {
  todo: 0,
  in_review: 0,
  in_progress: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};
test.each([false, true])(
  "a Plan row displays core wrap-up eligibility (eligible=%s)",
  async (wrap_up) => {
    bridge.invoke.mockImplementation(async (command: string) => {
      if (command !== "show_plan")
        throw new Error(`Unexpected read: ${command}`);
      return {
        plan: launch,
        counts: { ...emptyCounts, todo: 1, canceled: 1 },
        members: [],
        work_summary: { ...summary, blocked: 1, wrap_up },
      };
    });
    list(false, [launch]);
    const rows = await screen.findByRole("list", { name: "Active Plans" });
    expect(
      within(rows).getByRole("button", {
        name: "Open Plan Launch",
        description: wrap_up
          ? "Needs attention. Ready to wrap up. 0 of 1 done"
          : "1 blocked. 0 of 1 done",
      }),
    ).toBeTruthy();
    expect(bridge.invoke.mock.calls).toEqual([
      [
        "show_plan",
        {
          id: launch.id,
          includeMembers: false,
          limit: 0,
          offset: 0,
          workSummary: true,
        },
      ],
    ]);
  },
);

test.each([false, true])(
  "a completed Plan has the archive copy appropriate to its current view (archived=%s)",
  async (archived) => {
    const plan = { ...launch, archived };
    bridge.invoke.mockImplementation(async (command: string) => {
      if (command === "show_plan")
        return { plan, counts: { ...emptyCounts, done: 1 }, members: [] };
      return null;
    });
    list(archived, [plan]);
    const rows = await screen.findByRole("list", {
      name: archived ? "Archived Plans" : "Active Plans",
    });
    expect(
      within(rows).getByText(
        archived ? "All done" : "All done · ready to archive",
      ),
    ).toBeTruthy();
    expect(
      within(rows).getByRole("button", {
        name: "Open Plan Launch",
        description: archived
          ? "All done. 1 of 1 done"
          : "Needs attention. All done · ready to archive. 1 of 1 done",
      }),
    ).toBeTruthy();
  },
);

test("Plans first sort reviews then the newest change, and keep their positions until reopened", async () => {
  const plans = [
    launch,
    { ...launch, id: "recent", name: "Recent" },
    { ...launch, id: "review", name: "Review" },
  ];
  let updated = false;
  bridge.invoke.mockImplementation(
    async (command: string, args: { id?: string }) => {
      if (command === "show_plan") {
        const id = args.id ?? "";
        const review = updated ? id === launch.id : id === "review";
        return {
          plan: plans.find((plan) => plan.id === id),
          counts: {
            ...emptyCounts,
            in_review: review ? 1 : 0,
            todo: review ? 0 : 1,
          },
          members: [],
          work_summary: {
            ...summary,
            ready: Number(!review),
            updated_at:
              id === "recent" ? "2026-02-03T00:00:00Z" : memberChangedAt,
          },
        };
      }
      return null;
    },
  );
  const signal = fakeChangeSignal();
  const { unmount } = list(false, plans, {}, signal);
  const rows = await screen.findByRole("list", { name: "Active Plans" });
  function order(group: HTMLElement) {
    return within(group)
      .getAllByRole("listitem")
      .map((item) => within(item).getByRole("button"));
  }
  const firstOrder = ["Review", "Recent", "Launch"].map((name) =>
    within(rows).getByRole("button", { name: `Open Plan ${name}` }),
  );
  expect(order(rows)).toEqual(firstOrder);
  updated = true;
  act(() => signal.change());
  await within(rows).findByRole("button", {
    name: "Open Plan Launch",
    description: /1 in review/,
  });
  expect(order(rows)).toEqual(firstOrder);
  unmount();
  list(false, plans);
  const reopened = await screen.findByRole("list", { name: "Active Plans" });
  expect(order(reopened)).toEqual(
    ["Launch", "Recent", "Review"].map((name) =>
      within(reopened).getByRole("button", { name: `Open Plan ${name}` }),
    ),
  );
});

test("Plan row loading shows progress once ready and a failed refresh keeps the last read", async () => {
  vi.useFakeTimers();
  try {
    let fail = false;
    let resolveSummary: (value: unknown) => void = () => {};
    const loaded = new Promise((resolve) => {
      resolveSummary = resolve;
    });
    bridge.invoke.mockImplementation(async (command: string) => {
      if (command === "show_plan") {
        if (fail) throw { code: "failed", message: "Plan summary unavailable" };
        return loaded;
      }
      return null;
    });
    const plans = [launch];
    const signal = fakeChangeSignal();
    const page = list(false, plans, {}, signal);
    act(() => void vi.advanceTimersByTime(299));
    expect(screen.queryByRole("status", { name: "Loading Plans" })).toBeNull();
    act(() => void vi.advanceTimersByTime(1));
    const loadingPlans = screen.getByRole("status", { name: "Loading Plans" });
    expect(
      [...loadingPlans.querySelectorAll('[data-slot="skeleton"]')].every((el) =>
        el.hasAttribute("data-immediate"),
      ),
    ).toBe(true);

    await act(async () => {
      resolveSummary({
        plan: launch,
        counts: { ...emptyCounts, in_review: 1 },
        members: [],
        work_summary: summary,
      });
    });
    expect(screen.getByText("1 in review")).toBeTruthy();
    fail = true;
    await act(async () => {
      signal.change();
    });
    expect(screen.getByText("Couldn't load Plan details.")).toBeTruthy();
    expect(screen.getByText("1 in review")).toBeTruthy();
    expect(screen.getByText("0 of 1")).toBeTruthy();
    const failedReads = bridge.invoke.mock.calls.length;
    page.rerender(plansPage(false, plans, {}, signal, true));
    page.rerender(plansPage(false, plans, {}, signal));
    await act(async () => {});
    expect(bridge.invoke).toHaveBeenCalledTimes(failedReads);

    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.queryByText("Couldn't load Plan details.")).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

test("a failed Plan row preserves the other row's counts and retry only rereads the failure", async () => {
  const docs = { ...launch, id: "docs", name: "Docs" };
  let fail = true;
  bridge.invoke.mockImplementation(
    async (command: string, args: { id?: string }) => {
      if (command === "show_plan") {
        if (fail && args.id === docs.id) throw new Error("Plan summary failed");
        return {
          plan: args.id === docs.id ? docs : launch,
          counts: { ...emptyCounts, todo: 1 },
          members: [],
          work_summary: { ...summary, ready: 1 },
        };
      }
      return null;
    },
  );
  list(false, [launch, docs]);
  expect(
    await screen.findByRole("button", {
      name: "Open Plan Launch",
      description: "1 ready. 0 of 1 done",
    }),
  ).toBeTruthy();
  expect(
    screen.getByRole("button", {
      name: "Open Plan Docs",
      description: "Plan details unavailable",
    }),
  ).toBeTruthy();

  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await screen.findByRole("button", {
    name: "Open Plan Docs",
    description: "1 ready. 0 of 1 done",
  });
  const healthyReads = bridge.invoke.mock.calls.filter(
    ([command, args]) => command === "show_plan" && args.id === launch.id,
  );
  expect(healthyReads).toHaveLength(1);
});

test("Plan details catch up once when a hidden page is shown", async () => {
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_plan")
      return {
        plan: launch,
        counts: { ...emptyCounts, todo: 1 },
        members: [],
        work_summary: { ...summary, ready: 1 },
      };
    return null;
  });
  const signal = fakeChangeSignal();
  const plans = [launch];
  const page = list(false, plans, {}, signal);
  await screen.findByText("1 ready");
  const initial = bridge.invoke.mock.calls.length;
  page.rerender(plansPage(false, plans, {}, signal, true));
  await act(async () => {
    signal.change();
    signal.change();
  });
  expect(bridge.invoke).toHaveBeenCalledTimes(initial);

  page.rerender(plansPage(false, plans, {}, signal));
  await waitFor(() => expect(bridge.invoke).toHaveBeenCalledTimes(initial + 1));
});

test("a Plan that moved is unread unless it needs attention", async () => {
  setPreference("planLastLook", { [launch.id]: "2026-01-01T00:00:00Z" });
  let reviewing = false;
  bridge.invoke.mockImplementation(async (command: string) => {
    if (command === "show_plan")
      return {
        plan: launch,
        counts: {
          todo: 0,
          in_progress: Number(!reviewing),
          in_review: Number(reviewing),
          done: 0,
          canceled: 0,
          duplicate: 0,
        },
        members: [],
        work_summary: summary,
      };
    return null;
  });
  const signal = fakeChangeSignal();
  list(false, [launch], {}, signal);
  const name = "Open Plan Launch";
  expect(
    await screen.findByRole("button", {
      name,
      description: /Changed since you last looked.*1 in progress/,
    }),
  ).toBeTruthy();
  reviewing = true;
  act(() => signal.change());
  expect(
    await screen.findByRole("button", {
      name,
      description: /^Needs attention\. 1 in review/,
    }),
  ).toBeTruthy();
});
