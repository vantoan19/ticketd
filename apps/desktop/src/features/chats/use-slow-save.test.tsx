// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { useSlowSave } from "@/features/chats/use-slow-save";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const saving = (pending: boolean) =>
  renderHook(({ on }) => useSlowSave(on), { initialProps: { on: pending } });

test("saves that settle within 2 s never show, however often they repeat", () => {
  const view = saving(false);
  for (let i = 0; i < 10; i++) {
    view.rerender({ on: true });
    act(() => void vi.advanceTimersByTime(1_500));
    view.rerender({ on: false });
    act(() => void vi.advanceTimersByTime(100));
    expect(view.result.current).toBe(false);
  }
});

test("a save pending for 2 s shows, and stays at least 1 s after it settles", () => {
  const view = saving(true);
  act(() => void vi.advanceTimersByTime(1_999));
  expect(view.result.current).toBe(false);
  act(() => void vi.advanceTimersByTime(1));
  expect(view.result.current).toBe(true);

  view.rerender({ on: false });
  act(() => void vi.advanceTimersByTime(999));
  expect(view.result.current).toBe(true);
  act(() => void vi.advanceTimersByTime(1));
  expect(view.result.current).toBe(false);
});
