import { describe, expect, it } from "vitest";
import type { HtmlPreviewPart } from "@/features/attachments/html-preview-bridge";
import type { DesignPlace } from "../design-comments";
import { newParts, partFor } from "./compare";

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
const place = (selector: string | null, named: string) =>
  ({ selector, words: named }) as DesignPlace;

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

  it("is not guessed when none or several fit, or when the pin names no words", () => {
    expect(partFor(place("gone", "Cancel button"), there)).toBeNull();
    const twice = [element("a", "Pay button"), element("b", "Pay button")];
    expect(partFor(place("gone", "Pay button"), twice)).toBeNull();
    expect(partFor(place("a", "Pay button"), twice)?.selector).toBe("a");
    expect(partFor(place(null, "Area"), there)).toBeNull();
  });
});
