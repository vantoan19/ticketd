import { expect, test } from "vitest";
import { orderSidebarList } from "./sidebar-list-order";

function entries(length: number) {
  return Array.from({ length }, (_, index) => ({ id: `r${index + 1}` }));
}

test.each([
  [0, 0, 0],
  [1, 1, 0],
  [5, 5, 0],
  [6, 5, 1],
  [100, 5, 95],
])("lists %i rows with %i shown and %i hidden", (length, visible, hidden) => {
  const list = orderSidebarList(entries(length), [], {}, null);
  expect(list.visible).toHaveLength(visible);
  expect(list.hidden).toHaveLength(hidden);
});

test("pins keep their order, recency ties keep source order and the extra selection is excluded from the count", () => {
  const list = orderSidebarList(
    [...entries(12), { id: "r4" }],
    ["r12", "gone", "r11", "r12"],
    { r3: 10, r4: 10, r2: 1 },
    "r9",
  );
  expect(list.visible.map(({ id }) => id)).toEqual([
    "r12",
    "r11",
    "r3",
    "r4",
    "r2",
    "r1",
    "r5",
    "r9",
  ]);
  expect(list.hidden.map(({ id }) => id)).toEqual(["r6", "r7", "r8", "r10"]);
});

test("an entirely pinned list has zero hidden rows", () => {
  const rows = entries(8);
  const pinned = rows.map(({ id }) => id).reverse();
  const list = orderSidebarList(rows, pinned, {}, "gone");
  expect(list.visible.map(({ id }) => id)).toEqual(pinned);
  expect(list.hidden).toHaveLength(0);
});
