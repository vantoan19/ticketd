import { expect, test } from "vitest";
import type { Deck } from "@/lib/api/artifact-viewers";
import { enter, missingSentence } from "./slide-model";

const slide = (id: number) => ({
  id,
  background: null,
  shapes: [],
  missing: [],
});
const deck: Deck = {
  width: 960,
  height: 540,
  slides: [slide(300), slide(256)],
  pictures: [],
};

test("an entry opens the slide with its ID, wherever it stands", () => {
  expect(enter(deck, { kind: "slide", number: 1, id: 256 })).toEqual({
    index: 1,
    notice: null,
  });
});

test("a slide that is not in the version is named, and the start shows", () => {
  expect(enter(deck, { kind: "slide", number: 2, id: 999 })).toEqual({
    index: 0,
    notice: "Slide 2 is not in this version. Showing the start.",
  });
});

test("what a slide cannot draw is said in one sentence", () => {
  expect(missingSentence(["a chart", "a table", "ink"])).toBe(
    "This slide isn’t complete here. Not shown: a chart, a table and ink.",
  );
});
