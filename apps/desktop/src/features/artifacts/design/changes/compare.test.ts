import { describe, expect, it } from "vitest";
import type { HtmlPreviewPart } from "@/features/attachments/html-preview-bridge";
import type { DesignPlace } from "../design-comments";
import { framed, newParts, partFor } from "./compare";

/** A page as a list of `[tag, words, parent, look]`. */
const page = (
  ...rows: [string, string, number, string?][]
): HtmlPreviewPart[] =>
  rows.map(([tag, words, parent, look = ""], at) => ({
    tag,
    words,
    parent,
    look,
    x: 0,
    y: at,
    width: 10,
    height: 10,
  }));
const words = (parts: HtmlPreviewPart[]) => parts.map((each) => each.words);

describe("what a new version changed on a screen", () => {
  const before = page(
    ["main", "Payment Pay", -1],
    ["h1", "Payment", 0],
    ["button", "Pay", 0],
  );

  it("names the outermost new parts and leaves what was there", () => {
    const after = page(
      ["main", "Payment Total $76 Pay $76", -1],
      ["h1", "Payment", 0],
      ["div", "Total $76", 0],
      ["span", "Total", 2],
      ["span", "$76", 2],
      ["button", "Pay $76", 0],
    );
    expect(words(newParts(before, after))).toEqual(["Total $76", "Pay $76"]);
  });

  it("counts another look as changed, and nothing where nothing differs", () => {
    expect(newParts(before, before)).toEqual([]);
    const louder = page(
      ["main", "Payment Pay", -1],
      ["h1", "Payment", 0],
      ["button", "Pay", 0, "bigger"],
    );
    expect(words(newParts(before, louder))).toEqual(["Pay"]);
  });
});

const element = (
  selector: string,
  name: string,
  x = 0,
): Parameters<typeof partFor>[1][number] => ({
  selector,
  words: name,
  name,
  control: true,
  x,
  y: 0,
  width: 10,
  height: 10,
});
const place = (selector: string | null, named: string, control = true) =>
  ({ selector, words: named, control }) as DesignPlace;

describe("the part a pin was made on", () => {
  const there = [
    element("main > button:nth-of-type(1)", "Pay button", 1),
    element("main > button:nth-of-type(2)", "Back button", 2),
  ];

  it("is found by its address and words, or by words that only one part has", () => {
    expect(
      partFor(place("main > button:nth-of-type(1)", "Pay button"), there)?.x,
    ).toBe(1);
    expect(partFor(place("gone", "Back button"), there)?.x).toBe(2);
  });

  it("stays when only its words were changed", () => {
    const after = [
      element("main > button:nth-of-type(1)", "Pay $76 button", 1),
      element("main > button:nth-of-type(2)", "Back button", 2),
    ];
    expect(
      partFor(place("main > button:nth-of-type(1)", "Pay button"), after)?.x,
    ).toBe(1);
  });

  it("stays behind when the next card of a list moved up to its address", () => {
    const card = (at: number, name: string) =>
      element(`ul > li:nth-of-type(${at})`, `${name} card`);
    const was = [card(1, "Print 1"), card(2, "Print 2"), card(3, "Print 3")];
    const now = [card(1, "Print 1"), card(2, "Print 3")];
    const pinned = place("ul > li:nth-of-type(2)", "Print 2 card");
    expect(partFor(pinned, now, was)).toBeNull();
    // New words at the address are the same part, reworded.
    const renamed = [card(1, "Print 1"), card(2, "Poster")];
    expect(partFor(pinned, renamed, was)?.words).toBe("Poster card");
  });

  it("follows its words when a list changed its order", () => {
    const after = [
      element("ul > li:nth-of-type(1)", "Delivery button", 2),
      element("ul > li:nth-of-type(2)", "Payment button", 1),
    ];
    expect(
      partFor(place("ul > li:nth-of-type(1)", "Payment button"), after)?.x,
    ).toBe(1);
  });

  it("stays behind when another kind of part took its address", () => {
    const after = [element("main > button:nth-of-type(1)", "Email field")];
    expect(
      partFor(place("main > button:nth-of-type(1)", "Pay button"), after),
    ).toBeNull();
    const heading = [element("p:nth-of-type(1)", "Title “Total”")];
    heading[0]!.control = false;
    expect(
      partFor(place("p:nth-of-type(1)", "“Total”", false), heading),
    ).toBeNull();
  });

  it("is not guessed when none or several fit, or when the pin names no words", () => {
    expect(partFor(place("gone", "Cancel button"), there)).toBeNull();
    const twice = [element("a", "Pay button"), element("b", "Pay button")];
    expect(partFor(place("gone", "Pay button"), twice)).toBeNull();
    expect(partFor(place("a", "Pay button"), twice)?.selector).toBe("a");
    expect(partFor(place(null, "Area"), there)).toBeNull();
  });
});

describe("an outline of a new part", () => {
  const screen = { width: 100, height: 200 };
  const at = (x: number, y: number) => ({ x, y, width: 40, height: 20 });

  it("stays inside the screen's frame", () => {
    expect(framed(at(10, 30), screen, 5)).toEqual({
      left: 5,
      top: 25,
      width: 50,
      height: 30,
    });
    // Across an edge it is cut there.
    expect(framed(at(80, 190), screen, 5)).toEqual({
      left: 75,
      top: 185,
      width: 25,
      height: 15,
    });
  });

  it("is not drawn for a part wholly outside", () => {
    expect(framed(at(10, 200), screen, 5)).toBeNull();
    expect(framed(at(-40, 10), screen, 5)).toBeNull();
  });
});
