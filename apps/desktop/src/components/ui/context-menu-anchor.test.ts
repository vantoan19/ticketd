// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import {
  keepMenuInWindow,
  placeBesideRow,
} from "@/components/ui/context-menu-anchor";

const width = window.innerWidth;
afterEach(() => {
  window.innerWidth = width;
});

function pointAt(clientX: number) {
  const event = { clientX };
  keepMenuInWindow(event);
  return event.clientX;
}

it("leaves the pointer alone where the menu fits beside it", () => {
  window.innerWidth = 480;
  expect(pointAt(100)).toBe(100); // opens to the right
  expect(pointAt(400)).toBe(400); // flips to the left
  window.innerWidth = 1440;
  expect(pointAt(720)).toBe(720);
});

it("moves the anchor in when the menu fits on neither side of the pointer", () => {
  window.innerWidth = 480;
  // 242 + 256 runs past 464 and 242 - 256 past 16: open at 208, ending at 464.
  expect(pointAt(242)).toBe(208);
});

describe("placeBesideRow", () => {
  const row = { top: 700, bottom: 728 };
  it("opens below the row when the menu fits there", () => {
    expect(placeBesideRow({ top: 100, bottom: 128 }, 300, 800)).toEqual({
      y: 128,
    });
  });
  it("opens above the row, its bottom on the row's top, when below is too short", () => {
    expect(placeBesideRow(row, 300, 800)).toEqual({ y: 400 });
  });
  it("uses the side with more room, capped, when it fits neither", () => {
    expect(placeBesideRow(row, 900, 800)).toEqual({ y: 16, maxHeight: 684 });
    expect(placeBesideRow({ top: 40, bottom: 68 }, 900, 800)).toEqual({
      y: 68,
      maxHeight: 716,
    });
  });
});
