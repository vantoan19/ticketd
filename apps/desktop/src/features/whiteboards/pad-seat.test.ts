import { expect, it } from "vitest";
import type { Note } from "./api";
import { padSeat, padSize } from "./pad-seat";

const note = (x: number, y: number): Note => ({
  id: `${x},${y}`,
  board_id: "pad",
  body: "",
  x,
  y,
  width: 240,
  color: null,
  created_at: "",
});

it.each([
  ["an empty desk", [], "wide", { x: 208, y: -4, z: 1 }],
  [
    "the topmost row shows",
    [note(84, 64), note(348, -48)],
    "wide",
    { x: 208, y: 108, z: 1 },
  ],
  [
    "a note dragged away does not move the card",
    [note(84, 64), note(900, -500)],
    "wide",
    { x: 208, y: -4, z: 1 },
  ],
  ["85% at 1024", [note(84, 64)], "mid", { x: 183, y: 6, z: 0.85 }],
  [
    "480 shows the first two columns",
    [note(84, 64)],
    "slim",
    { x: -64, y: 126, z: 456 / 504 },
  ],
  [
    "480 moves to the last two for a newest third",
    [note(84, 64), note(612, 64)],
    "slim",
    { x: -303, y: 126, z: 456 / 504 },
  ],
] as const)("%s", (_, notes, size, seat) => {
  expect(padSeat(notes, size)).toEqual(seat);
});

it("keeps three columns whole at each window size", () => {
  expect([1180, 976, 480].map(padSize)).toEqual(["wide", "mid", "slim"]);
});
