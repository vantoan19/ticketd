import { describe, expect, it } from "vitest";
import { arrange } from "./arrange";

const screen = (id: string, width = 390, height = 720) => ({
  id,
  title: id,
  width,
  height,
  destination: { file: "index.html", query: "", hash: id },
});
const flow = (id: string, steps: string[]) => ({ id, title: id, steps });
const places = (of: ReturnType<typeof arrange>) =>
  of.screens.map(({ id, x, y }) => [id, x, y]);

describe("the arrangement of a Design's screens", () => {
  it("gives each flow a row under its title, then the rest, each screen once", () => {
    const laid = arrange({
      screens: ["bag", "pay", "done", "empty"].map((id) => screen(id)),
      states: [
        {
          id: "declined",
          title: "Card declined",
          screen: "pay",
          destination: { file: "index.html", query: "", hash: "declined" },
        },
      ],
      flows: [
        flow("buy", ["bag", "pay", "done"]),
        flow("fail", ["pay", "declined"]),
      ],
    });
    expect(places(laid)).toEqual([
      ["bag", 0, 0],
      ["pay", 470, 0],
      ["done", 940, 0],
      ["declined", 0, 1000],
      ["empty", 0, 2000],
    ]);
    expect(laid.titles).toEqual([
      { id: "buy", title: "buy", x: 0, y: -20 },
      { id: "fail", title: "fail", x: 0, y: 980 },
      { id: "", title: "Other", x: 0, y: 1980 },
    ]);
  });

  it("starts a new row before wide screens run too far", () => {
    const laid = arrange({
      screens: Array.from({ length: 8 }, (_, at) =>
        screen(`s${at}`, 1440, 900),
      ),
      states: [],
      flows: [],
    });
    expect(places(laid)[5]).toEqual(["s5", 7600, 0]);
    expect(places(laid)[6]).toEqual(["s6", 0, 1130]);
  });

  it("keeps mixed sizes apart and wraps a long list after twelve", () => {
    const laid = arrange({
      screens: [
        screen("wide", 1440, 900),
        ...Array.from({ length: 12 }, (_, at) => screen(`s${at + 1}`)),
      ],
      states: [],
      flows: [],
    });
    expect(places(laid).slice(0, 3)).toEqual([
      ["wide", 0, 0],
      ["s1", 1520, 0],
      ["s2", 1990, 0],
    ]);
    // The second row starts under the tallest screen of the first.
    expect(places(laid).at(-1)).toEqual(["s12", 0, 1130]);
    expect(laid.titles).toEqual([]);
  });
});
