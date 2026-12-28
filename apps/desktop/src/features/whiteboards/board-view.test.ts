import { expect, it } from "vitest";
import type { Note } from "./api";
import { fitView, readingOrder, revealView, zoomView } from "./board-view";

const size = { w: 1180, h: 884 };

it("fits everything between the tools and the field, at 100% at most", () => {
  expect(fitView([], size)).toEqual({ x: 0, y: 0, z: 1 });
  expect(fitView([{ x: 84, y: 64, w: 240, h: 64 }], size)).toEqual({
    x: 408,
    y: 314,
    z: 1,
  });
  expect(fitView([{ x: 0, y: 0, w: 2200, h: 100 }], size).z).toBe(0.5);
});

it("moves the canvas only for what is out of sight", () => {
  const view = { x: 0, y: 0, z: 1 };
  const inside = { x: 100, y: 100, w: 240, h: 64 };
  expect(revealView([inside], view, size)).toBe(view);
  const above = { x: 100, y: -200, w: 240, h: 64 };
  expect(revealView([above], view, size, true)).toEqual({ x: 0, y: 260, z: 1 });
  expect(revealView([above], view, size)).toEqual({ x: 392, y: 578, z: 1 });
});

it("zooms about the middle and stops at the limits", () => {
  const view = { x: 0, y: 0, z: 1 };
  expect(zoomView(view, 9, size)).toEqual({ x: -590, y: -442, z: 2 });
});

it("reads rows first, then left to right", () => {
  const note = (id: string, x: number, y: number) => ({ id, x, y }) as Note;
  expect(
    readingOrder([
      note("c", 84, 112),
      note("b", 348, 64),
      note("a", 84, 72),
    ]).map((n) => n.id),
  ).toEqual(["a", "b", "c"]);
});

it("moves the canvas for an added note only as far as that note needs", () => {
  const view = { x: 0, y: 0, z: 1 };
  const note = { w: 240, h: 64 };
  const to = (x: number, y: number) =>
    revealView([{ x, y, ...note }], view, size, true);
  // Past the right and bottom edges: the margins kept are 16 and 92.
  expect(to(1100, 400)).toEqual({ x: -176, y: 0, z: 1 });
  expect(to(400, 900)).toEqual({ x: 0, y: -172, z: 1 });
  // Past the left edge, beside the tools: 84.
  expect(to(-100, 400)).toEqual({ x: 184, y: 0, z: 1 });
});
