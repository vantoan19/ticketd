// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Ticket } from "@/lib/api/client";
import type { TicketCommandScope } from "@/lib/ticket-command-actions";
import { deferred } from "@/lib/workspace-reads/test-support";
import { TestReads } from "@/lib/workspace-reads/testing";
import { bridgeDefault, unknownCommands } from "@/test/bridge-defaults";
import { useTicketCommands } from "./use-ticket-commands";

const bridge = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => bridge);
afterEach(() => {
  bridge.invoke.mockReset();
  expect(unknownCommands.splice(0)).toEqual([]);
});

const ticket = (status: string): Ticket => ({
  id: "1",
  reference: "T-KQ1",
  title: "One",
  body: "",
  status,
  trashed: false,
  tags: [],
  project_id: null,
  plan_id: null,
  availability: null,
  parent: null,
  children: [],
  prerequisites: [],
});

// What the core holds and the status the next read answers.
let stored: Ticket;
beforeEach(() => {
  stored = ticket("Todo");
  bridge.invoke.mockImplementation(
    async (command: string, args?: { patch?: { status: string } }) => {
      if (command === "show_ticket") return stored;
      if (command === "change_ticket") {
        stored = { ...stored, status: args?.patch?.status ?? stored.status };
        return stored;
      }
      return bridgeDefault(command);
    },
  );
});

function mount(
  initialTicket: Ticket | null,
  scope: TicketCommandScope = "Status",
) {
  const close = vi.fn();
  const refresh = vi.fn(async () => {});
  const hook = renderHook(
    (props: { open: boolean; initialTicket: Ticket | null }) =>
      useTicketCommands({
        reference: "T-KQ1",
        scope,
        query: "",
        projects: [],
        plans: [],
        close,
        refresh,
        ...props,
      }),
    { initialProps: { open: true, initialTicket }, wrapper: TestReads },
  );
  return { hook, close, refresh };
}

test("a reminder saved after the palette closes leaves a fresh request for its next use", async () => {
  const saved = deferred<null>();
  const snooze = vi
    .fn()
    .mockReturnValueOnce(saved.promise)
    .mockResolvedValue(null);
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return stored;
    if (command === "reminder") return null;
    if (command === "set_reminder") return snooze(args);
    return bridgeDefault(command);
  });

  const { hook } = mount(stored, "Reminder");
  await act(async () => {});
  const value = hook.result.current.options[0]!.value;
  let first!: Promise<void>;
  act(() => {
    first = hook.result.current.apply(value);
  });
  hook.rerender({ open: false, initialTicket: stored });
  await act(async () => {
    saved.resolve(null);
    await first;
  });
  hook.rerender({ open: true, initialTicket: stored });
  await act(async () => {});
  await act(() => hook.result.current.apply(value));

  expect(snooze).toHaveBeenCalledTimes(2);
  expect(snooze.mock.calls[0]?.[0].requestId).not.toBe(
    snooze.mock.calls[1]?.[0].requestId,
  );
});

test("Mark as duplicate keeps its Ticket after the palette closes, though nothing else holds it", async () => {
  // The palette's cached copy answers, but its own read has not.
  const read = deferred<Ticket>();
  bridge.invoke.mockImplementation(async (command: string) =>
    command === "show_ticket" ? read.promise : bridgeDefault(command),
  );
  const { hook, close } = mount(ticket("Todo"));
  await act(() => hook.result.current.apply("Duplicate"));
  expect(close).toHaveBeenCalled();
  // Closing drops the palette's Ticket; the list does not hold it either.
  hook.rerender({ open: false, initialTicket: null });
  expect(hook.result.current.duplicate).toBe(true);
  expect(hook.result.current.ticket?.reference).toBe("T-KQ1");
});

test("choosing the status a stale copy shows still writes when the Ticket has moved on", async () => {
  // A CLI change moved the Ticket after the cached copy was read.
  stored = ticket("In progress");
  const { hook, close, refresh } = mount(ticket("Todo"));
  await act(() => hook.result.current.apply("Todo"));
  expect(bridge.invoke).toHaveBeenCalledWith(
    "change_ticket",
    expect.objectContaining({ patch: { status: "Todo" } }),
  );
  expect(close).toHaveBeenCalled();
  // The write is reported with the Ticket it returned.
  expect(refresh).toHaveBeenCalledWith(
    expect.objectContaining({ status: "Todo" }),
  );
});

test("choosing the status the Ticket really has closes without writing", async () => {
  const { hook, close, refresh } = mount(ticket("Todo"));
  await act(() => hook.result.current.apply("Todo"));
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
  expect(refresh).not.toHaveBeenCalled();
  expect(close).toHaveBeenCalled();
});

test("a Duplicate outcome keeps the displayed visit through the canonical review", async () => {
  stored = {
    ...ticket("Todo"),
    place: {
      workflow: { id: "bugs", name: "Fixing bugs" },
      step: {
        id: "triage",
        name: "Triage",
        kind: "Todo",
        color: "neutral",
        start: true,
        default: true,
      },
      ticket_type: null,
      visit: { id: "triage-visit", since: "2027-01-01T12:00:00Z" },
      ways: [
        {
          outcome: "repeat",
          name: "Already reported",
          to: {
            id: "duplicate",
            name: "Duplicate",
            kind: "Duplicate",
            color: "neutral",
          },
          way: "end",
          basis: "shown-decision",
          instead: false,
        },
      ],
    },
  };
  const send = vi.fn().mockResolvedValue({
    ticket: { ...ticket("Duplicate"), duplicate_of: "T-KQ2" },
    decision_id: "decision",
  });
  bridge.invoke.mockImplementation(async (command: string, args?: object) => {
    if (command === "show_ticket") return stored;
    if (command === "decide_step") return send(args);
    return bridgeDefault(command);
  });
  const { hook } = mount(stored);
  const submit = hook.result.current.prepareDuplicateOutcome("outcome:repeat");
  expect(submit).toBeTypeOf("function");
  hook.unmount();
  expect(send).not.toHaveBeenCalled();
  await submit?.(
    { canonical: "T-KQ2", expected_canonical: "T-KQ2", decisions: [] },
    "request",
  );
  expect(send).toHaveBeenCalledWith({
    reference: "T-KQ1",
    visit: "triage-visit",
    outcome: "repeat",
    basis: "shown-decision",
    requestId: "request",
    duplicate: {
      canonical: "T-KQ2",
      expected_canonical: "T-KQ2",
      decisions: [],
    },
  });
});

test("the picker offers a source's ticket only the statuses its source takes", async () => {
  stored = {
    ...ticket("Todo"),
    source: {
      ownership: "external",
      provider_name: "GitHub",
      status_choices: ["Todo", "In progress"],
    } as NonNullable<Ticket["source"]>,
  };
  const { hook } = mount(stored);
  await act(async () => {});
  const option = (value: string) =>
    hook.result.current.options.find((entry) => entry.value === value);

  expect(option("In progress")?.disabled).toBeUndefined();
  expect(option("Done")).toMatchObject({
    disabled: true,
    reason: "Status choices follow GitHub.",
  });
  await act(() => hook.result.current.apply("Done"));
  expect(bridge.invoke).not.toHaveBeenCalledWith(
    "change_ticket",
    expect.anything(),
  );
});
