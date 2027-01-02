import { describe, expect, it } from "vitest";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import {
  destinationsOf,
  frameSource,
  lanesOf,
  matchDestination,
  playReducer,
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
const order = ["bag", "payment", "declined", "receipt"];
const reduce = playReducer(design, order);
const play = (from: string | null, flow: string | null = null) =>
  reduce(null, { type: "play", from, flow })!;

describe("a played Design", () => {
  it("follows the prototype where it leads and goes back the way it came", () => {
    let state = play("bag");
    state = reduce(state, { type: "reached", id: "payment" })!;
    state = reduce(state, { type: "reached", id: "receipt" })!;
    state = reduce(state, { type: "back" })!;
    expect(state.id).toBe("payment");
    state = reduce(state, { type: "back" })!;
    expect(state.id).toBe("bag");
    expect(reduce(state, { type: "stop" })).toBeNull();
  });

  it("plays from the screen you are at, in the flow that holds it", () => {
    expect(play("declined")).toMatchObject({
      id: "declined",
      flow: "failed",
    });
  });

  it("keeps the step where a flow shows a screen twice", () => {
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
    const reducer = playReducer(twice, order);
    let state = reducer(null, { type: "play", from: null, flow: null })!;
    for (let step = 0; step < 3; step++)
      state = reducer(state, { type: "next" })!;
    expect(state).toMatchObject({ id: "payment", at: 3 });
    state = reducer(state, { type: "back" })!;
    expect(state).toMatchObject({ id: "receipt", at: 2 });
  });

  it("returns to the screen last shown from a place that is no screen", () => {
    let state = reduce(play("bag"), { type: "next" })!;
    const shown = state.id;
    state = reduce(state, { type: "away" })!;
    expect(state.id).toBe(shown);
    state = reduce(state, { type: "back" })!;
    expect(state).toMatchObject({ id: shown, away: false });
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
