// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { observeMeasuredLine } from "./line-resize-observer";

afterEach(() => vi.unstubAllGlobals());

it("fits a line that comes into view and leaves one that is hidden as it was", () => {
  let report!: (...lines: Element[]) => void;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: ResizeObserverCallback) {
        report = (...lines) =>
          callback(
            lines.map((target) => ({ target }) as ResizeObserverEntry),
            this as unknown as ResizeObserver,
          );
      }
      observe() {}
      unobserve() {}
    },
  );
  const fitted: string[] = [];
  const line = (name: string, visible: boolean) => {
    const element = document.createElement("div");
    element.checkVisibility = () => visible;
    observeMeasuredLine(element, () => fitted.push(name));
    return element;
  };
  const lines = [line("shown", true), line("hidden", false)];
  report(...lines);
  expect(fitted).toEqual(["shown"]);
});
