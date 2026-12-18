// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { applyTokens, reducedTokens, rootTokens } from "@/test/motion-tokens";
import { useListCascade } from "./use-list-cascade";

// The list's cascade is one-shot (DESIGN.md section 12): it is asked for when
// the list replaces the Board, or replaces placeholders that were shown, and
// cleared once taken. Placeholders show only after the loading delay (300ms).

type Props = { layout: "list" | "board"; waiting: boolean };
const start = (props: Props) =>
  renderHook((now: Props) => useListCascade(now.layout, now.waiting), {
    initialProps: props,
  });

let restoreTokens: () => void;
beforeEach(() => {
  vi.useFakeTimers();
  restoreTokens = applyTokens(rootTokens);
});
afterEach(() => {
  cleanup();
  restoreTokens();
  vi.useRealTimers();
});

test("the list on screen from the start has no cascade", () => {
  const { result } = start({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(false);
});

test("back from the Board the rows cascade, once", () => {
  const { result, rerender } = start({ layout: "board", waiting: false });
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(true);
  act(() => result.current.done());
  expect(result.current.cascade).toBe(false);
  // A later change in the list does not bring it back.
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(false);
});

test("going to the Board asks for nothing", () => {
  const { result, rerender } = start({ layout: "list", waiting: false });
  rerender({ layout: "board", waiting: false });
  expect(result.current.cascade).toBe(false);
});

test("rows that replace placeholders that were shown cascade, once", () => {
  const { result, rerender } = start({ layout: "list", waiting: true });
  expect(result.current.cascade).toBe(false);
  // Past the loading delay the placeholders are on screen.
  act(() => vi.advanceTimersByTime(300));
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(true);
  act(() => result.current.done());
  expect(result.current.cascade).toBe(false);
});

test("a read that ended inside the loading delay showed nothing, so its rows do not cascade", () => {
  const { result, rerender } = start({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(290));
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(false);
  // Nor does the timer, once the wait is over, show placeholders afterwards.
  act(() => vi.advanceTimersByTime(1000));
  expect(result.current.cascade).toBe(false);
});

test("each wait is timed on its own: a short one after a long one does not cascade", () => {
  const { result, rerender } = start({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(400));
  rerender({ layout: "list", waiting: false });
  act(() => result.current.done());
  rerender({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(100));
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(false);
});

test("the delay reads the --dur-loading-delay token and stays 300 ms under reduced motion", () => {
  restoreTokens();
  restoreTokens = applyTokens({ ...rootTokens, ...reducedTokens });
  const reduced = start({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(299));
  reduced.rerender({ layout: "list", waiting: false });
  expect(reduced.result.current.cascade).toBe(false);

  const reducedSlow = start({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(300));
  reducedSlow.rerender({ layout: "list", waiting: false });
  expect(reducedSlow.result.current.cascade).toBe(true);

  restoreTokens();
  restoreTokens = applyTokens({ ...rootTokens, "--dur-loading-delay": "0ms" });
  const { result, rerender } = start({ layout: "list", waiting: true });
  act(() => vi.advanceTimersByTime(0));
  rerender({ layout: "list", waiting: false });
  expect(result.current.cascade).toBe(true);
});

test("placeholders appearing later ask for nothing", () => {
  const { result, rerender } = start({ layout: "list", waiting: false });
  rerender({ layout: "list", waiting: true });
  expect(result.current.cascade).toBe(false);
});

test("cold-start immediateInitial shows continuous placeholders at 0 ms and cascades when settled", () => {
  type ColdProps = Props & { resetKey: string; immediateInitial: boolean };
  const coldStart = renderHook(
    (now: ColdProps) =>
      useListCascade(now.layout, now.waiting, now.resetKey, {
        immediateInitial: now.immediateInitial,
      }),
    {
      initialProps: {
        layout: "list",
        waiting: true,
        resetKey: "all",
        immediateInitial: true,
      },
    },
  );
  expect(coldStart.result.current.showPlaceholders).toBe(true);
  expect(coldStart.result.current.continuousPlaceholders).toBe(true);
  expect(coldStart.result.current.cascade).toBe(false);

  // Even a fast read (< 300 ms) cascades real rows over the continuous skeletons.
  act(() => vi.advanceTimersByTime(50));
  coldStart.rerender({
    layout: "list",
    waiting: false,
    resetKey: "all",
    immediateInitial: true,
  });
  expect(coldStart.result.current.showPlaceholders).toBe(false);
  expect(coldStart.result.current.continuousPlaceholders).toBe(false);
  expect(coldStart.result.current.cascade).toBe(true);

  act(() => coldStart.result.current.done());
  // Subsequent waits revert to the 300 ms waiting delay.
  coldStart.rerender({
    layout: "list",
    waiting: true,
    resetKey: "ready",
    immediateInitial: true,
  });
  expect(coldStart.result.current.showPlaceholders).toBe(false);
  expect(coldStart.result.current.continuousPlaceholders).toBe(false);
});

test("immediateInitial resets to 300 ms delay if scope changes while waiting or when not waiting at mount", () => {
  type ColdProps = Props & { resetKey: string; immediateInitial: boolean };
  const coldReset = renderHook(
    (now: ColdProps) =>
      useListCascade(now.layout, now.waiting, now.resetKey, {
        immediateInitial: now.immediateInitial,
      }),
    {
      initialProps: {
        layout: "list",
        waiting: true,
        resetKey: "all",
        immediateInitial: true,
      },
    },
  );
  expect(coldReset.result.current.showPlaceholders).toBe(true);
  coldReset.rerender({
    layout: "list",
    waiting: true,
    resetKey: "ready",
    immediateInitial: true,
  });
  expect(coldReset.result.current.showPlaceholders).toBe(false);
  expect(coldReset.result.current.continuousPlaceholders).toBe(false);

  const notWaiting = renderHook(() =>
    useListCascade("list", false, "all", { immediateInitial: true }),
  );
  expect(notWaiting.result.current.showPlaceholders).toBe(false);
  expect(notWaiting.result.current.continuousPlaceholders).toBe(false);
});
