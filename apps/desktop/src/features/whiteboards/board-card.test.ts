import { expect, it } from "vitest";
import { previewLayout } from "./board-card";

it("draws a card's groups and connectors with its notes, scaled together", () => {
  const note = (id: string, y: number, group: string | null) => ({
    id,
    x: 0,
    y,
    width: 240,
    color: null,
    text: id,
    picture: null,
    group,
    connects: id === "a" ? ["b"] : [],
  });
  const drawn = previewLayout(
    {
      board: { id: "b1", name: "Spring" },
      notes: [note("a", 0, "g"), note("b", 200, null)],
      count: 2,
      changed_at: null,
      left: 0,
      top: 0,
      width: 240,
    } as never,
    new Map([
      ["a", 100],
      ["b", 100],
    ]),
    374,
  );
  // The group's name stands 44px above its note, so the drawing starts there.
  expect(drawn.notes[0]).toMatchObject({ x: 20, y: 38, w: 120, h: 50 });
  expect(drawn.groups).toEqual([{ x: 16, y: 16, w: 128, h: 76 }]);
  expect(drawn.d).toBe("M80 88C80 111 80 111 80 134");
});
