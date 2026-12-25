// @vitest-environment jsdom
import { act, cleanup, fireEvent, renderHook } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { useBandContinuity } from "./use-band-continuity";

afterEach(() => {
  cleanup();
  document.body.replaceChildren();
});

test("the pointer crossing into the pane draws nothing, and still holds a new band back", () => {
  const pane = document.body.appendChild(document.createElement("main"));
  const outside = document.body.appendChild(document.createElement("nav"));
  let draws = 0;
  const { result, rerender } = renderHook(
    ({ band }) => {
      draws += 1;
      return useBandContinuity(band, pane, "tickets");
    },
    { initialProps: { band: false } },
  );
  const before = draws;
  for (let crossing = 0; crossing < 3; crossing += 1) {
    fireEvent.pointerEnter(pane);
    fireEvent.pointerLeave(pane, { relatedTarget: outside });
  }
  fireEvent.pointerEnter(pane);
  expect(draws).toBe(before);

  // The pointer is over the pane: its content must not move under it.
  rerender({ band: true });
  expect(result.current).toBe(false);
  act(() => void fireEvent.pointerLeave(pane, { relatedTarget: outside }));
  expect(result.current).toBe(true);
});
