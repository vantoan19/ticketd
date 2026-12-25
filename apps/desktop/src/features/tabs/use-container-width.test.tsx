// @vitest-environment jsdom
import { act, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useContainerWidth } from "./use-container-width";

afterEach(() => vi.unstubAllGlobals());

it("keeps its width, and draws nothing, while its page is hidden", () => {
  let report!: (width: number) => void;
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: ResizeObserverCallback) {
        report = (width) =>
          callback(
            [{ contentRect: { width } } as ResizeObserverEntry],
            this as unknown as ResizeObserver,
          );
      }
      observe() {}
      disconnect() {}
    },
  );
  const widths: number[] = [];
  function Page() {
    const { connect, width } = useContainerWidth();
    widths.push(width);
    return <div ref={connect} />;
  }
  render(<Page />);
  act(() => report(900));
  widths.length = 0;
  act(() => report(0));
  expect(widths).toEqual([]);
  act(() => report(700));
  expect(widths).toEqual([700]);
});
