import { describe, expect, it } from "vitest";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import {
  destinationsOf,
  frameSource,
  lanesOf,
  matchDestination,
  playReducer,
  previousStep,
} from "./design-model";

const at = (hash: string) => ({ file: "index.html", query: "", hash });
const screen = (id: string) => ({
  id,
  title: id,
  width: 340,
  height: 648,
  destination: at(id),
  page: "",
  position: null,
});
const design: ArtifactDesign = {
  screens: [screen("bag"), screen("payment"), screen("receipt")],
  states: [
    {
      id: "declined",
      title: "Card declined",
      screen: "payment",
      destination: at("declined"),
      page: "",
      position: null,
    },
    {
      id: "checking",
      title: "Checking payment",
      screen: "payment",
      destination: at("checking"),
      page: "",
      position: null,
    },
    {
      id: "empty",
      title: "Empty bag",
      screen: "bag",
      destination: at("empty"),
      page: "",
      position: null,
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
  pages: [],
  sections: [],
  notes: [],
  controls: [],
  omitted: [],
};
const reduce = playReducer(design);
const play = (from: string | null, flow: string | null = null) =>
  reduce(null, { type: "play", from, flow })!;

describe("a played Design", () => {
  it("plays from the flow's start, follows the prototype, goes back and restarts", () => {
    let state = play(null);
    expect(state.selected).toBe("bag");
    state = reduce(state, { type: "reached", id: "payment" })!;
    state = reduce(state, { type: "reached", id: "receipt" })!;
    expect(previousStep(design, state)).toBe("payment");
    state = reduce(state, { type: "back" })!;
    expect(state.selected).toBe("payment");
    state = reduce(state, { type: "restart" })!;
    expect(state).toMatchObject({ selected: "bag", history: [] });
    expect(reduce(state, { type: "stop" })).toBeNull();
  });

  it("plays from the screen you are at, in the flow that holds it", () => {
    expect(play("declined")).toMatchObject({
      selected: "declined",
      flow: "failed",
    });
  });

  it("offers no step back where a flow shows the screen twice", () => {
    const twice = {
      ...design,
      flows: [
        {
          id: "again",
          title: "Again",
          steps: ["bag", "payment", "receipt", "payment"],
        },
      ],
    };
    const state = playReducer(twice)(null, {
      type: "play",
      from: "payment",
      flow: null,
    })!;
    expect(previousStep(twice, state)).toBeUndefined();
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
