import { describe, expect, it } from "vitest";
import { farFrom, routes } from "./arrows";

const screen = (id: string, x: number, y = 0) => ({
  id,
  x,
  y,
  width: 390,
  height: 720,
});
/** A row of three, and one under the first. */
const screens = [
  screen("shop", 0),
  screen("bag", 470),
  screen("pay", 940),
  screen("declined", 0, 1000),
];
const flow = (...steps: string[]) => ({
  id: steps.join(),
  title: "",
  steps,
});

describe("where screens lead", () => {
  it("draws neighbors short and keeps the rest for the screen pointed at", () => {
    const found = routes(
      [flow("shop", "bag", "pay", "declined"), flow("pay", "shop")],
      screens,
    );
    expect(found.near.map((each) => each.id)).toEqual(["shop>bag", "bag>pay"]);
    expect(found.near[0]!.d).toBe("M404 360H454");
    expect([...found.far]).toEqual([["pay", ["declined", "shop"]]]);
  });

  it("draws a pair once, and nothing to itself or to a screen elsewhere", () => {
    const found = routes(
      [
        flow("shop", "shop", "bag", "shop", "bag"),
        flow("bag", "gone", "pay"),
        flow("shop", "bag"),
      ],
      screens,
    );
    expect(found.near.map((each) => each.id)).toEqual(["shop>bag"]);
    expect([...found.far]).toEqual([["bag", ["shop"]]]);
  });

  it("comes down onto a screen below from above, and back under a row", () => {
    const found = routes(
      [flow("pay", "declined"), flow("pay", "shop")],
      screens,
    );
    const [down, back] = farFrom(found, "pay", 1);
    expect(down).toMatchObject({ id: "pay>declined", turn: 90, y: 992 });
    expect(back).toMatchObject({ id: "pay>shop", turn: -90, y: 736 });
    expect(farFrom(found, "shop", 1)).toEqual([]);
  });
});
