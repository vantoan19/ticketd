// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { GroupImperativeHandle, Layout } from "react-resizable-panels";
import { setLayoutWhenReady } from "./set-layout-when-ready";

let panels: Layout;
const setLayout = vi.fn((layout: Layout) => {
  // react-resizable-panels throws on a layout naming other panels.
  if (Object.keys(layout).length !== Object.keys(panels).length)
    throw new Error("Invalid panel layout");
  return layout;
});
const group = {
  current: {
    getLayout: () => panels,
    setLayout,
  } as unknown as GroupImperativeHandle,
};
const three = { list: 30, detail: 35, beside: 35 };

beforeEach(() => {
  vi.useFakeTimers();
  setLayout.mockClear();
});
afterEach(() => vi.useRealTimers());

it("waits for a pane that has just mounted before setting a layout that names it", () => {
  panels = { list: 40, detail: 60 };
  setLayoutWhenReady(group, three);
  expect(setLayout).not.toHaveBeenCalled();
  panels = { list: 40, detail: 30, beside: 30 };
  vi.advanceTimersToNextFrame();
  expect(setLayout).toHaveBeenCalledExactlyOnceWith(three);
});

it("sets at once when the panels already match, and stops when cancelled", () => {
  panels = { list: 40, detail: 30, beside: 30 };
  setLayoutWhenReady(group, three);
  expect(setLayout).toHaveBeenCalledExactlyOnceWith(three);

  setLayout.mockClear();
  panels = { list: 40, detail: 60 };
  const cancel = setLayoutWhenReady(group, three);
  cancel();
  panels = { list: 40, detail: 30, beside: 30 };
  vi.advanceTimersToNextFrame();
  expect(setLayout).not.toHaveBeenCalled();
});

it("gives up rather than set a layout the group never holds", () => {
  panels = { list: 40, detail: 60 };
  setLayoutWhenReady(group, three, 3);
  for (let i = 0; i < 10; i++) vi.advanceTimersToNextFrame();
  expect(setLayout).not.toHaveBeenCalled();
});
