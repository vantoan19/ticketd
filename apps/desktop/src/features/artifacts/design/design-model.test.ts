import { describe, expect, it } from "vitest";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import {
  destinationsOf,
  frameSource,
  initialSelection,
  lanesOf,
  matchDestination,
  previousStep,
  selectionReducer,
  shownSteps,
} from "./design-model";

const at = (hash: string) => ({ file: "index.html", query: "", hash });
const screen = (id: string) => ({
  id,
  title: id,
  width: 340,
  height: 648,
  destination: at(id),
});
const design: ArtifactDesign = {
  screens: [screen("bag"), screen("payment"), screen("receipt")],
  states: [
    {
      id: "declined",
      title: "Card declined",
      screen: "payment",
      destination: at("declined"),
    },
    {
      id: "checking",
      title: "Checking payment",
      screen: "payment",
      destination: at("checking"),
    },
    {
      id: "empty",
      title: "Empty bag",
      screen: "bag",
      destination: at("empty"),
    },
  ],
  flows: [
    { id: "checkout", title: "Checkout", steps: ["bag", "payment", "receipt"] },
    {
      id: "failed",
      title: "Failed card",
      steps: ["bag", "payment", "declined"],
    },
  ],
};
const reduce = selectionReducer(design);
const start = initialSelection(design);

describe("a Design's selection", () => {
  it("keeps the chosen state through Focus and Overview", () => {
    let state = reduce(start, { type: "choose", id: "checking" });
    state = reduce(state, { type: "focus" });
    state = reduce(state, { type: "overview" });
    expect(state.selected).toBe("checking");
  });

  it("shows a state no flow holds beside its screen", () => {
    const state = reduce(start, { type: "choose", id: "checking" });
    expect(state.flow).toBeNull();
    expect(shownSteps(design, state.flow, state.selected)).toEqual([
      "payment",
      "checking",
    ]);
  });

  it("plays from the flow's start, follows the prototype, goes back and restarts", () => {
    let state = reduce(start, { type: "play" });
    expect(state.selected).toBe("bag");
    state = reduce(state, { type: "reached", id: "payment" });
    state = reduce(state, { type: "reached", id: "receipt" });
    expect(previousStep(design, state)).toBe("payment");
    state = reduce(state, { type: "back" });
    expect(state.selected).toBe("payment");
    state = reduce(state, { type: "restart" });
    expect(state).toMatchObject({ selected: "bag", history: [] });
    expect(reduce(state, { type: "stop" })).toMatchObject({
      play: false,
      focus: true,
      selected: "bag",
    });
  });

  it("ignores what a still preview reports", () => {
    expect(reduce(start, { type: "reached", id: "receipt" })).toBe(start);
  });
});

describe("a Design's destinations", () => {
  it("matches only the exact page, query and fragment", () => {
    const all = destinationsOf(design);
    expect(
      matchDestination(all, { path: "index.html", query: "", hash: "empty" }),
    ).toBe("empty");
    expect(
      matchDestination(all, {
        path: "index.html",
        query: "a=1",
        hash: "empty",
      }),
    ).toBeNull();
  });

  it("builds a source inside the preview's own scope", () => {
    expect(
      frameSource(
        {
          url: "http://127.0.0.1:1/p/t/index.html",
          origin: "http://127.0.0.1:1",
          token: "t",
          nonce: "n",
          linkNonce: "l",
          pages: [],
        },
        { file: "a b.html", query: "x=1", hash: "h" },
      ),
    ).toBe("http://127.0.0.1:1/p/t/a%20b.html?x=1#h");
  });

  it("collects what no flow names in a last lane", () => {
    expect(lanesOf(design).at(-1)).toMatchObject({
      title: "Other",
      steps: ["checking", "empty"],
    });
  });
});
