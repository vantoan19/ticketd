import { expect, it } from "vitest";
import { regroup, wells, wire } from "./arrange";

const box = (x: number, y: number, h = 92) => ({ x, y, w: 240, h });

it("draws a connector square to the nearest sides, as the design does", () => {
  // Screen 4.4: two notes one above the other.
  expect(wire(box(84, 64), box(84, 192, 116))).toEqual({
    d: "M204 156C204 172 204 172 204 188",
    head: "M199 182L204 188L209 182",
  });
  // Screen 4.3: from a note to the one beside it.
  expect(wire(box(84, 192, 92), box(348, 192, 92)).head).toBe(
    "M338 233L344 238L338 243",
  );
});

it("boxes a group 8px around its notes with 44px for its name", () => {
  const notes = [
    { id: "a", group: "g", box: box(620, 108) },
    { id: "b", group: "g", box: box(868, 232, 44) },
    { id: "c", box: box(0, 0) },
  ];
  expect(wells(notes)).toEqual(
    new Map([["g", { x: 612, y: 64, w: 504, h: 220 }]]),
  );
});

it("moves a note into the group it is dropped on and out of the one it leaves", () => {
  const before = [
    { id: "a", group: "g", box: box(600, 100) },
    { id: "b", group: "g", box: box(600, 200) },
    { id: "c", box: box(0, 0) },
  ];
  const drop = (id: string, x: number, y: number) =>
    regroup([{ id, x, y }], before);
  expect(drop("c", 610, 160)).toEqual([
    { id: "c", x: 610, y: 160, group: "g" },
  ]);
  expect(drop("a", 0, 500)).toEqual([{ id: "a", x: 0, y: 500, group: "" }]);
  expect(drop("c", 40, 40)).toEqual([{ id: "c", x: 40, y: 40 }]);
  // Carrying every note of a group moves the group.
  const both = [
    { id: "a", x: 0, y: 400 },
    { id: "b", x: 0, y: 500 },
  ];
  expect(regroup(both, before)).toEqual(both);
});
