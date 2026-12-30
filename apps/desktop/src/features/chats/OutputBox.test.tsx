// @vitest-environment jsdom

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { OutputBox } from "./OutputBox";

let layout: () => void;
class OutputResizeObserver {
  constructor(callback: () => void) {
    layout = callback;
  }
  observe() {}
  disconnect() {}
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

test("output actions react to width and height independently as the pane is resized", () => {
  let width = 400;
  let height = 160;
  vi.stubGlobal("ResizeObserver", OutputResizeObserver);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(
    () => width,
  );
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(140);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(
    () => height,
  );
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(80);
  const output = "A short line";
  const open = vi.fn();
  render(
    <OutputBox
      id="build"
      command="npm run build"
      output={output}
      onOpen={open}
    />,
  );

  const wrap = () => screen.queryByRole("button", { name: "Wrap" });
  const openTab = () => screen.queryByRole("button", { name: "Open in tab" });
  expect(wrap()).toBeNull();
  expect(openTab()).toBeNull();
  expect(screen.getByRole("button", { name: "Copy output" })).toBeTruthy();

  width = 100;
  act(() => layout());
  expect(wrap()?.getAttribute("aria-pressed")).toBe("false");
  expect(openTab()).toBeTruthy();

  width = 400;
  height = 60;
  act(() => layout());
  expect(wrap()).toBeNull();
  fireEvent.click(openTab()!);
  expect(open).toHaveBeenCalledWith(
    { command: "npm run build", text: output, wrap: false },
    expect.any(HTMLElement),
  );

  height = 160;
  act(() => layout());
  expect(openTab()).toBeNull();
});

test("the output region reads command first and Copy retains the line breaks", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  render(
    <OutputBox
      id="check"
      command={"npm test\n--run"}
      output={"first\nsecond"}
    />,
  );
  const region = screen.getByRole("region", { name: "Output of npm test" });
  expect(region.textContent).toBe("$ npm test\n--run\n\nfirst\nsecond");
  fireEvent.click(screen.getByRole("button", { name: "Copy output" }));
  await waitFor(() =>
    expect(writeText).toHaveBeenCalledWith("npm test\n--run\n\nfirst\nsecond"),
  );
});

test("a vertical scrollbar only offers Wrap when it clips the output text", () => {
  let textRight = 47;
  const range = document.createRange();
  range.getBoundingClientRect = () => ({ right: textRight }) as DOMRect;
  vi.spyOn(document, "createRange").mockReturnValue(range);
  vi.stubGlobal("ResizeObserver", OutputResizeObserver);
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(676);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(
    function (this: HTMLElement) {
      return this.getAttribute("role") === "region" ? 666 : 676;
    },
  );
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(760);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(264);
  render(
    <OutputBox id="task" command="check" output="row 35" onOpen={vi.fn()} />,
  );

  const wrap = () => screen.queryByRole("button", { name: "Wrap" });
  expect(wrap()).toBeNull();
  expect(screen.getByRole("button", { name: "Open in tab" })).toBeTruthy();

  textRight = 670;
  act(() => layout());
  expect(wrap()).toBeTruthy();
});
