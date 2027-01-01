// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import {
  keepDesignPlace,
  keepPlace,
  lastDesignPlace,
  lastPlace,
} from "./last-place";

afterEach(() => localStorage.clear());

test("each exact version keeps the slide or range it was left at", () => {
  keepPlace("deck", "v1", { kind: "slide", number: 3, id: 258 });
  keepPlace("deck", "v2", { kind: "slide", number: 1, id: 256 });
  keepPlace("sheet", "v1", { kind: "range", sheet: "Orders", range: "D2:D4" });
  keepPlace("deck", "v1", { kind: "slide", number: 4, id: 260 });

  expect(lastPlace("deck", "v1")).toEqual({
    kind: "slide",
    number: 4,
    id: 260,
  });
  expect(lastPlace("deck", "v2")).toEqual({
    kind: "slide",
    number: 1,
    id: 256,
  });
  expect(lastPlace("sheet", "v1")).toMatchObject({ range: "D2:D4" });
  expect(lastPlace("deck", "v3")).toBeUndefined();
});

test("a Design screen is not kept, and unreadable storage is ignored", () => {
  keepPlace("design", "v1", { kind: "screen", id: "payment" });
  expect(lastPlace("design", "v1")).toBeUndefined();
  localStorage.setItem("ticketd:artifact-places", "{");
  expect(lastPlace("deck", "v1")).toBeUndefined();
});

test("a Design is kept for its Artifact, with its version and camera", () => {
  const view = { x: 620.5, y: 300, z: 0.91 };
  keepDesignPlace("checkout", {
    version: "v3",
    latest: true,
    screen: "payment",
    view,
  });
  keepDesignPlace("checkout", { version: "v2", latest: false });

  expect(lastDesignPlace("checkout")).toEqual({ version: "v2", latest: false });
  keepDesignPlace("checkout", {
    version: "v3",
    latest: true,
    screen: "payment",
    view,
  });
  expect(lastDesignPlace("checkout")).toEqual({
    version: "v3",
    latest: true,
    screen: "payment",
    view,
  });
});

test("the last 100 Artifacts are remembered, together with the other types", () => {
  keepPlace("deck", "v1", { kind: "slide", number: 2, id: 1 });
  keepPlace("deck", "v2", { kind: "slide", number: 3, id: 2 });
  for (let n = 0; n < 99; n++)
    keepDesignPlace(`design-${n}`, { version: "v", latest: true });
  expect(lastPlace("deck", "v1")).toBeDefined();

  keepDesignPlace("one-more", { version: "v", latest: true });
  expect(lastPlace("deck", "v1")).toBeUndefined();
  expect(lastPlace("deck", "v2")).toBeUndefined();
  expect(lastDesignPlace("design-0")).toBeDefined();
});

test("a broken stored Design place is dropped part by part", () => {
  localStorage.setItem(
    "ticketd:artifact-places",
    JSON.stringify([
      ["old", { version: 7 }],
      ["bad-view", { version: "v1", view: { x: null, y: 1, z: 1 }, page: 3 }],
      "junk",
    ]),
  );
  expect(lastDesignPlace("old")).toBeUndefined();
  expect(lastDesignPlace("bad-view")).toEqual({
    version: "v1",
    latest: true,
  });
});
