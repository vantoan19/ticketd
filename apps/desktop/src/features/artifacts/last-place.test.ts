// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { keepPlace, lastPlace } from "./last-place";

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
