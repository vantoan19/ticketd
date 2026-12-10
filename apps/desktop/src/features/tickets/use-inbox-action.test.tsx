// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  renderHook,
  screen,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Ticket } from "@/lib/api/client";
import { BridgeFailure } from "@/lib/api/bridge-failure";
import { StatusLineRegion } from "@/components/ui/status-line";
import type { StatusLineMessage } from "@/components/ui/use-status-line";
import { useInboxAction } from "./use-inbox-action";

afterEach(cleanup);

const ticket = { id: "1", reference: "T-KQ1" } as Ticket;
const conflict = new BridgeFailure(
  "conflict",
  "Ticket status revision changed",
);

test("a conflicting Inbox write refreshes the current record without offering Retry", async () => {
  const reload = vi.fn();
  const save = vi.fn().mockRejectedValue(conflict);
  const { result } = renderHook(() => useInboxAction(reload), {
    wrapper: StatusLineRegion,
  });

  await act(() => result.current.perform("Moved T-KQ1 to Done", save));

  expect(reload.mock.calls).toEqual([[]]);
  expect(screen.getByRole("alert").textContent).toContain(
    "It changed elsewhere since it was loaded.",
  );
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(save).toHaveBeenCalledOnce();
});

test("a conflicting Inbox Undo refreshes the record without restoring attention or offering Retry", async () => {
  const reload = vi.fn();
  const undo = vi.fn().mockRejectedValue(conflict);
  const restoreReview = vi.fn();
  const { result } = renderHook(() => useInboxAction(reload), {
    wrapper: StatusLineRegion,
  });
  await act(() =>
    result.current.perform(
      "Moved T-KQ1 to Done",
      async () => ticket,
      undo,
      undefined,
      {
        action: "restore review attention",
        run: restoreReview,
      },
    ),
  );

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  });

  expect(reload.mock.calls).toEqual([[ticket], []]);
  expect(screen.getByRole("alert").textContent).toContain(
    "Couldn't undo. It changed elsewhere since it was loaded.",
  );
  expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(undo).toHaveBeenCalledOnce();
  expect(restoreReview).not.toHaveBeenCalled();
});

test("an unconfirmed Inbox write can retry the original request", async () => {
  const reload = vi.fn();
  const save = vi
    .fn()
    .mockRejectedValueOnce(new Error("No reply"))
    .mockResolvedValueOnce(ticket);
  const { result } = renderHook(() => useInboxAction(reload), {
    wrapper: StatusLineRegion,
  });
  await act(() => result.current.perform("Moved T-KQ1 to Done", save));

  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  });

  expect(save).toHaveBeenCalledTimes(2);
  expect(reload.mock.calls).toEqual([[ticket]]);
});

/** Performs an action, then runs the Undo its status line offers. */
async function performThenUndo(followUp: () => Promise<void>) {
  const shown: StatusLineMessage[] = [];
  const line = {
    show: (message: StatusLineMessage) => void shown.push(message),
    dismiss: () => {},
  };
  const order: string[] = [];
  const reload = async (returned?: Ticket) => {
    order.push(
      returned ? "reported the restored Ticket" : "reported the action",
    );
  };
  const { result } = renderHook(() => useInboxAction(reload, line));
  await act(() =>
    result.current.perform(
      "Moved T-KQ1 to Done",
      async () => undefined,
      async () => ticket,
      "save the Inbox action",
      {
        action: "show it under Needs you again",
        run: async () => {
          order.push("followed the Undo");
          await followUp();
        },
      },
    ),
  );
  const undo = shown.at(-1)?.undo;
  expect(undo).toBeTypeOf("function");
  shown.length = 0;
  // The status line shows its own failure when the Undo rejects, so a rejection here fails the test.
  await act(async () => {
    await undo?.();
  });
  return { order, shown };
}

test("an Undo is reported as soon as it is written, before what follows it", async () => {
  const { order, shown } = await performThenUndo(async () => {});
  expect(order).toEqual([
    "reported the action",
    "reported the restored Ticket",
    "followed the Undo",
  ]);
  expect(shown).toEqual([]);
});

test("what follows an Undo failing is its own failure, not the Undo failing", async () => {
  const { order, shown } = await performThenUndo(async () => {
    throw new Error("disk is full");
  });
  expect(order).toContain("reported the restored Ticket");
  expect(shown).toHaveLength(1);
  expect(shown[0]?.tone).toBe("error");
  expect(shown[0]?.message).toContain("Couldn't show it under Needs you again");
  expect(shown[0]?.message.toLowerCase()).not.toContain("undo");
});
