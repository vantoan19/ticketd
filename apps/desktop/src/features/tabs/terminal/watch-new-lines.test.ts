import { expect, test, vi } from "vitest";
import { watchNewLines } from "./watch-new-lines";

test("counts what comes in once the scrollback is full", () => {
  const listeners: Record<string, () => void> = {};
  const on = (name: string) => (listener: () => void) => {
    listeners[name] = listener;
    return { dispose: () => {} };
  };
  // A full scrollback: `baseY` stays put however much is written.
  const active = { viewportY: 9_000, baseY: 10_000 };
  const told = vi.fn();
  watchNewLines(
    {
      buffer: { active },
      element: undefined,
      onScroll: on("scroll"),
      onLineFeed: on("lineFeed"),
      onWriteParsed: on("written"),
    } as unknown as Parameters<typeof watchNewLines>[0],
    told,
  );
  listeners["lineFeed"]?.();
  listeners["lineFeed"]?.();
  listeners["written"]?.();
  expect(told).toHaveBeenLastCalledWith(2);

  active.viewportY = active.baseY;
  listeners["scroll"]?.();
  expect(told).toHaveBeenLastCalledWith(0);
});
