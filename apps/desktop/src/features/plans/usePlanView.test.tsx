// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import { useState } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { usePlanProgress } from "@/features/plans/plan-reads";
import { usePlanView } from "@/features/plans/usePlanView";
import { useTicketWorkspace } from "@/features/tickets/useTicketWorkspace";
import type { Ticket } from "@/lib/api/client";
import { plansClient } from "@/lib/api/plans";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);

const counts = {
  todo: 1,
  in_progress: 0,
  in_review: 0,
  done: 0,
  canceled: 0,
  duplicate: 0,
};
const ticket: Ticket = {
  id: "1",
  reference: "T-1",
  title: "One",
  body: "",
  status: "Todo",
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: "plan-1",
  availability: "Ready",
  parent: null,
  children: [],
  prerequisites: [],
};
let planName: string;
let member: boolean;
const log: string[] = [];

beforeEach(() => {
  planName = "Launch";
  member = true;
  log.length = 0;
  bridge.invoke.mockImplementation(
    async (command: string, args?: Record<string, unknown>) => {
      log.push(command);
      switch (command) {
        case "find_tickets_with_updates": {
          const tickets = member ? [ticket] : [];
          return args?.projection
            ? { items: tickets, omitted: false }
            : tickets.map((item) => ({ ticket: item, latest_update: null }));
        }
        case "count_tickets":
          return { total: 1, ...counts };
        case "list_plans":
          return [
            { id: "plan-1", name: planName, archived: false, purpose: "" },
          ];
        case "show_plan":
          return {
            plan: {
              id: "plan-1",
              name: planName,
              archived: false,
              purpose: "",
            },
            counts,
            members: member
              ? [
                  {
                    reference: "T-1",
                    title: "One",
                    status: "Todo",
                    project_id: null,
                    availability: "Ready",
                  },
                ]
              : [],
          };
        case "change_plan":
          planName = (args?.name as string | null) ?? planName;
          return null;
        case "set_plan":
          member = false;
          return null;
        default:
          return bridgeDefault(command, args as never);
      }
    },
  );
});
afterEach(() => {
  cleanup();
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

const reads = (command: string) => log.filter((c) => c === command).length;
const turns = async () => {
  for (let turn = 0; turn < 10; turn += 1) await act(async () => {});
};

// The App wiring: the workspace owns the shared version and the list, and the
// Plan view sits beside it as TicketWorkspaceView places it.
function Pane() {
  useTicketWorkspace(vi.fn(), vi.fn());
  const plan = usePlanView("plan-1");
  const [renamed, setRenamed] = useState(false);
  return (
    <>
      <button
        type="button"
        onClick={() =>
          void plan
            .apply(() => plansClient.change("plan-1", "Renamed", null))
            .then(() => setRenamed(true))
        }
      >
        Rename
      </button>
      <button
        type="button"
        onClick={() =>
          void plan.apply(() => plansClient.setMember("T-1", null))
        }
      >
        Remove
      </button>
      <output aria-label="name">{plan.view?.plan.name ?? "none"}</output>
      <output aria-label="members">
        {plan.view?.members.length ?? "none"}
      </output>
      <output aria-label="after">{renamed ? plan.view?.plan.name : ""}</output>
    </>
  );
}

async function open() {
  render(
    <TestReads>
      <Pane />
    </TestReads>,
  );
  await waitFor(() =>
    expect(screen.getByLabelText("name").textContent).toBe("Launch"),
  );
  await turns();
}

test("the header shows the new name by the time the action resolves", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Rename" }));
  await waitFor(() =>
    expect(screen.getByLabelText("after").textContent).not.toBe(""),
  );
  expect(screen.getByLabelText("after").textContent).toBe("Renamed");
});

test("an action that changes the Plan's members reads the Plan once", async () => {
  await open();
  const before = reads("show_plan");
  fireEvent.click(screen.getByRole("button", { name: "Remove" }));
  await waitFor(() =>
    expect(screen.getByLabelText("members").textContent).toBe("0"),
  );
  await turns();
  expect(reads("show_plan") - before).toBe(1);
});

test("Plan progress refreshes healthy siblings and retries only failed or malformed entries", async () => {
  const signal = fakeChangeSignal();
  const ids = ["broken", "healthy", "malformed", "gone"];
  const plans = ids.map((id) => ({ id, archived: false }));
  plans.push({ id: "archived", archived: true });
  const refreshed = { ...counts, in_review: 2 };
  bridge.invoke
    .mockResolvedValueOnce(Object.fromEntries(ids.map((id) => [id, counts])))
    .mockResolvedValueOnce({
      broken: { code: "failed", message: "private status detail" },
      healthy: refreshed,
      malformed: { ...counts, todo: -1 },
    })
    .mockResolvedValueOnce({ broken: refreshed, malformed: refreshed });
  const { result } = renderHook(() => usePlanProgress(plans), {
    wrapper: ({ children }) => (
      <TestReads signal={signal}>{children}</TestReads>
    ),
  });
  await waitFor(() => expect(result.current.value("gone")).toEqual(counts));
  expect(result.current.failure).toBeUndefined();
  await act(async () => signal.change());
  await waitFor(() => expect(result.current.failure?.action).toBe("retry"));
  expect(result.current.value("healthy")).toEqual(refreshed);
  expect(result.current.value("broken")).toEqual(counts);
  expect(result.current.value("malformed")).toEqual(counts);
  expect(result.current.value("gone")).toBeNull();
  expect(result.current.failure?.details).toBe("private status detail");
  expect(result.current.failure?.sentence).not.toContain(
    "private status detail",
  );
  await act(async () => result.current.retry());
  expect(result.current.failure).toBeUndefined();
  expect(result.current.value("broken")).toEqual(refreshed);
  expect(result.current.value("malformed")).toEqual(refreshed);
  expect(bridge.invoke.mock.calls).toEqual([
    ["active_plan_counts", { ids }],
    ["active_plan_counts", { ids }],
    ["active_plan_counts", { ids: ["broken", "malformed"] }],
  ]);
});

test("progress beyond the 500-Plan batch limit survives a failed first batch", async () => {
  const plans = Array.from({ length: 501 }, (_, index) => ({
    id: `p${index}`,
    archived: false,
  }));
  bridge.invoke
    .mockRejectedValueOnce(new Error("failed batch"))
    .mockResolvedValueOnce({ p500: counts });
  const { result } = renderHook(() => usePlanProgress(plans), {
    wrapper: TestReads,
  });
  await waitFor(() => expect(result.current.value("p500")).toEqual(counts));
  expect(result.current.value("p499")).toBeUndefined();
  expect(result.current.failure?.action).toBe("retry");
  bridge.invoke.mockResolvedValueOnce({ p499: counts });
  await act(async () => result.current.retry());
  expect(result.current.failure).toBeUndefined();
  expect(result.current.value("p499")).toEqual(counts);
  expect(result.current.value("p500")).toEqual(counts);
  const firstBatch = plans.slice(0, 500).map((plan) => plan.id);
  expect(bridge.invoke.mock.calls).toEqual([
    ["active_plan_counts", { ids: firstBatch }],
    ["active_plan_counts", { ids: ["p500"] }],
    ["active_plan_counts", { ids: firstBatch }],
  ]);
});

test("a permanent Plan failure stays visible after retrying only the recoverable one", async () => {
  const first = { id: "p1", archived: false };
  const second = { id: "p2", archived: false };
  bridge.invoke
    .mockRejectedValueOnce({ code: "forbidden", message: "Cannot read" })
    .mockRejectedValueOnce(new Error("temporary failure"))
    .mockResolvedValueOnce({ p2: counts });
  const { result, rerender } = renderHook(usePlanProgress, {
    initialProps: [first],
    wrapper: TestReads,
  });
  await waitFor(() => expect(result.current.failure?.code).toBe("forbidden"));
  rerender([first, second]);
  await waitFor(() => expect(result.current.failure?.action).toBe("retry"));
  await act(async () => result.current.retry());
  expect(result.current.value("p2")).toEqual(counts);
  expect(result.current.failure?.code).toBe("forbidden");
  expect(bridge.invoke.mock.calls).toEqual([
    ["active_plan_counts", { ids: ["p1"] }],
    ["active_plan_counts", { ids: ["p2"] }],
    ["active_plan_counts", { ids: ["p2"] }],
  ]);
});
