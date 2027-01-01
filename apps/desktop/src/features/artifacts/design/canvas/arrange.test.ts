import { describe, expect, it } from "vitest";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { arrange, type Rect } from "./arrange";

type Position = { x: number; y: number } | null;

const screen = (
  id: string,
  width = 390,
  height = 720,
  position: Position = null,
  page = "",
) => ({
  id,
  title: id,
  width,
  height,
  destination: { file: "index.html", query: "", hash: id },
  page,
  position,
});
const at = (id: string, x: number, y: number) => screen(id, 390, 720, { x, y });
const flow = (id: string, steps: string[]) => ({ id, title: id, steps });
const section = (
  id: string,
  screens: string[],
  position: Position = null,
  page = "",
) => ({ id, title: id, screens, position, page });
const note = (
  id: string,
  section: string | null = null,
  position: Position = null,
) => ({ id, text: id, width: null, page: "", section, position });
const of = (parts: Partial<ArtifactDesign>): ArtifactDesign => ({
  screens: [],
  states: [],
  flows: [],
  pages: [],
  sections: [],
  notes: [],
  controls: [],
  omitted: [],
  ...parts,
});
const places = (laid: ReturnType<typeof arrange>) =>
  laid.screens.map(({ id, x, y }) => [id, x, y]);
const overlap = (a: Rect, b: Rect) =>
  a.x < b.x + b.width &&
  b.x < a.x + a.width &&
  a.y < b.y + b.height &&
  b.y < a.y + a.height;

describe("the arrangement of a Design's screens", () => {
  it("gives each flow a row under its title, then the rest, each screen once", () => {
    const laid = arrange(
      of({
        screens: ["bag", "pay", "done", "empty"].map((id) => screen(id)),
        states: [
          {
            id: "declined",
            title: "Card declined",
            screen: "pay",
            destination: { file: "index.html", query: "", hash: "declined" },
            page: "",
            position: null,
          },
        ],
        flows: [
          flow("buy", ["bag", "pay", "done"]),
          flow("fail", ["pay", "declined"]),
        ],
      }),
    );
    expect(places(laid)).toEqual([
      ["bag", 0, 0],
      ["pay", 470, 0],
      ["done", 940, 0],
      ["declined", 0, 1000],
      ["empty", 0, 2000],
    ]);
    // Each is also told its room, which is another test's matter.
    expect(laid.titles).toMatchObject([
      { id: "buy", title: "buy", x: 0, y: -20 },
      { id: "fail", title: "fail", x: 0, y: 980 },
      { id: "", title: "Other", x: 0, y: 1980 },
    ]);
  });

  it("keeps mixed sizes apart and wraps a long list after twelve", () => {
    const laid = arrange(
      of({
        screens: [
          screen("wide", 1440, 900),
          ...Array.from({ length: 12 }, (_, n) => screen(`s${n + 1}`)),
        ],
      }),
    );
    expect(places(laid).slice(0, 3)).toEqual([
      ["wide", 0, 0],
      ["s1", 1520, 0],
      ["s2", 1990, 0],
    ]);
    // The second row starts under the tallest screen of the first.
    expect(places(laid).at(-1)).toEqual(["s12", 0, 1130]);
    expect(laid.titles).toEqual([]);
  });

  it.each([
    [
      "all placed",
      [at("a", 0, 0), at("b", 900, 40)],
      [
        ["a", 0, 0],
        ["b", 900, 40],
      ],
    ],
    [
      "one placed in the middle",
      [screen("a"), at("b", 470, 0), screen("c")],
      [
        ["b", 470, 0],
        ["a", 470, 1000],
        ["c", 940, 1000],
      ],
    ],
    [
      "one placed far to the left and above",
      [screen("a"), at("b", -5000, -3000)],
      [
        ["b", -5000, -3000],
        ["a", -5000, -2000],
      ],
    ],
  ])("arranges the rest around what is placed: %s", (_, screens, expected) => {
    expect(places(arrange(of({ screens })))).toEqual(expected);
  });

  it("makes each section a row of its screens and notes, then the rest", () => {
    const laid = arrange(
      of({
        screens: ["a", "b", "c"].map((id) => screen(id)),
        sections: [section("buy", ["b", "a"])],
        flows: [flow("all", ["c", "b", "a"])],
        notes: [note("own", "buy"), note("loose")],
      }),
    );
    expect(places(laid)).toEqual([
      ["b", 0, 0],
      ["a", 470, 0],
      ["c", 0, 1000],
    ]);
    expect(laid.titles.map(({ title, y }) => [title, y])).toEqual([
      ["buy", -20],
      ["Other", 980],
    ]);
    expect(laid.notes.map(({ id, x, y }) => [id, x, y])).toEqual([
      ["own", 940, 0],
      ["loose", 0, 2000],
    ]);
    expect(laid.sections).toEqual([
      { title: "buy", ids: ["b", "a"] },
      { title: "Other", ids: ["c"] },
    ]);
  });

  it("never covers what is placed, also in a section placed in part", () => {
    const laid = arrange(
      of({
        screens: [at("a", 0, 0), screen("b"), screen("c", 1440, 900)],
        sections: [section("s", ["a", "b"], { x: 0, y: -96 })],
        notes: [note("fixed", null, { x: 0, y: 900 }), note("after", "s")],
      }),
    );
    expect(laid.titles).toContainEqual({ id: "s", title: "s", x: 0, y: -96 });
    const all = [...laid.screens, ...laid.notes];
    for (const one of all)
      for (const other of all)
        if (one !== other) expect(overlap(one, other)).toBe(false);
    expect(laid.screens.map((each) => each.id).sort()).toEqual(["a", "b", "c"]);
  });

  it("keeps a placed note inside the room it was given", () => {
    // As an imported canvas has it: long words above a row of screens.
    const words = "A long line about this screen. ".repeat(20);
    const laid = arrange(
      of({
        screens: [at("below", 0, 400), at("beside", 500, 0)],
        notes: [
          { ...note("n", null, { x: 0, y: 0 }), text: words, width: 800 },
        ],
      }),
    );
    const [placed] = laid.notes;
    for (const each of laid.screens) expect(overlap(placed!, each)).toBe(false);
    // The letters shrink so that the words still fit that box.
    expect(placed!.fit).toBeLessThan(2.77);
    expect(placed!.fit).toBeGreaterThan(0);
  });

  it("lets a note with room of its own keep its largest letters", () => {
    const laid = arrange(of({ notes: [note("n", null, { x: 0, y: 0 })] }));
    expect(laid.notes[0]!.fit).toBe(2.77);
  });

  it("starts the rows of a lone placed title right under it", () => {
    const laid = arrange(
      of({
        screens: [screen("a")],
        sections: [section("s", ["a"], { x: 100, y: -96 })],
      }),
    );
    expect(places(laid)).toEqual([["a", 100, -76]]);
  });

  it("reads placed sections from the top, each in rows, by what stands under them", () => {
    const laid = arrange(
      of({
        screens: [
          at("low", 0, 2000),
          at("right", 900, 30),
          at("left", 0, 0),
          at("outside", -900, 0),
        ],
        sections: [
          section("second", [], { x: 0, y: 1900 }),
          section("first", [], { x: 0, y: -100 }),
        ],
      }),
    );
    expect(laid.sections).toEqual([
      { title: "first", ids: ["left", "right"] },
      { title: "second", ids: ["low"] },
      { title: "Other", ids: ["outside"] },
    ]);
  });

  it("shows each page its own screens, sections and notes", () => {
    const design = of({
      pages: [
        { id: "one", title: "One" },
        { id: "two", title: "Two" },
      ],
      screens: [
        screen("a", 390, 720, null, "one"),
        screen("b", 390, 720, null, "two"),
      ],
      flows: [flow("all", ["a", "b"])],
      notes: [{ ...note("n"), page: "two" }],
    });
    expect(arrange(design).screens.map((each) => each.id)).toEqual(["a"]);
    expect(arrange(design).notes).toEqual([]);
    const two = arrange(design, "two");
    expect(two.screens.map((each) => each.id)).toEqual(["b"]);
    expect(two.notes.map((each) => each.id)).toEqual(["n"]);
  });

  it("arranges 111 screens without any covering another", () => {
    const screens = Array.from({ length: 111 }, (_, n) =>
      n % 7 === 0 ? screen(`s${n}`, 1440, 900) : screen(`s${n}`),
    );
    screens[50] = screen("s50", 390, 720, { x: 200, y: 200 });
    const laid = arrange(of({ screens })).screens;
    expect(laid).toHaveLength(111);
    for (const [n, one] of laid.entries())
      for (const other of laid.slice(n + 1))
        expect(overlap(one, other)).toBe(false);
  });

  it("says how much room each screen's name and each title have above them", () => {
    const laid = arrange(
      of({
        screens: [
          at("top", 0, 0),
          at("under", 100, 800),
          at("beside", 2000, 800),
        ],
        sections: [
          section("s", [], { x: 0, y: 780 }),
          section("next", [], { x: 1500, y: 780 }),
        ],
      }),
    );
    const screens = new Map(laid.screens.map((each) => [each.id, each]));
    // Only what stands over it takes its room.
    expect(screens.get("top")!.above).toBeUndefined();
    expect(screens.get("under")!.above).toBe(80);
    expect(screens.get("beside")!.above).toBeUndefined();
    const [first, second] = laid.titles;
    expect(first).toMatchObject({ above: 60, across: 1500 });
    expect(second!.above).toBeUndefined();
    expect(second!.across).toBeUndefined();
  });

  it("leaves a title no room where a screen stands where it would", () => {
    const laid = arrange(
      of({
        screens: [at("tall", 0, 0)],
        sections: [section("s", [], { x: 100, y: 500 })],
      }),
    );
    expect(laid.titles[0]!.above).toBe(-220);
  });

  it("tells a note how far down the next screen and title are", () => {
    const laid = arrange(
      of({
        screens: [at("low", 0, 900)],
        sections: [section("s", [], { x: 0, y: 700 })],
        notes: [note("n", null, { x: 40, y: 100 })],
      }),
    );
    expect(laid.notes[0]).toMatchObject({ under: 800, underTitle: 600 });
  });
});
