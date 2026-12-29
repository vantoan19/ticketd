// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useTodaySend } from "./use-today-send";

function Example({ submit }: { submit: () => Promise<void> }) {
  const { schedule, pending } = useTodaySend();
  return (
    <button
      type="button"
      disabled={pending}
      onClick={() =>
        schedule({
          message: "Answering",
          send: submit,
          onError: () => {},
        })
      }
    >
      Answer
    </button>
  );
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("Undo and closing the window each prevent an answer from being sent", async () => {
  const submit = vi.fn(async () => {});
  const { unmount } = render(
    <StatusLineRegion inside>
      <Example submit={submit} />
    </StatusLineRegion>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Answer" }));
  act(() => vi.advanceTimersByTime(4_999));
  expect(submit).not.toHaveBeenCalled();
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  });
  act(() => vi.advanceTimersByTime(5_001));
  expect(submit).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Answer" }));
  unmount();
  act(() => vi.advanceTimersByTime(5_001));
  expect(submit).not.toHaveBeenCalled();
});

test("switching views keeps the send and its Undo in the window status line", async () => {
  const submit = vi.fn(async () => {});
  const { rerender } = render(
    <StatusLineRegion inside>
      <Example submit={submit} />
    </StatusLineRegion>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Answer" }));
  rerender(
    <StatusLineRegion inside>
      <p>Inbox</p>
    </StatusLineRegion>,
  );
  expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
  expect(submit).not.toHaveBeenCalled();
  await act(async () => {
    vi.advanceTimersByTime(5_000);
  });
  expect(submit).toHaveBeenCalledTimes(1);
});

test("hovering pauses the send, which only happens once after five unpaused seconds", async () => {
  const submit = vi.fn(async () => {});
  render(
    <StatusLineRegion inside>
      <Example submit={submit} />
    </StatusLineRegion>,
  );
  fireEvent.click(screen.getByRole("button", { name: "Answer" }));
  act(() => vi.advanceTimersByTime(4_000));
  const status = screen.getByRole("status");
  fireEvent.pointerEnter(status);
  act(() => vi.advanceTimersByTime(8_000));
  expect(submit).not.toHaveBeenCalled();
  fireEvent.pointerLeave(status);
  await act(async () => {
    vi.advanceTimersByTime(1_000);
  });
  expect(submit).toHaveBeenCalledTimes(1);
});
