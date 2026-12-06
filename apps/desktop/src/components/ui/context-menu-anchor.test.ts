// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";
import { keepMenuInWindow } from "@/components/ui/context-menu-anchor";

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
