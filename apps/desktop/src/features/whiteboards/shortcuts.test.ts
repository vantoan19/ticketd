import { expect, it } from "vitest";
import { keyGlyph, shortcut, SHORTCUTS } from "@/lib/shortcuts";

// The design's list for Settings, screen 7.2, in its order.
it("lists the Whiteboards keys as the design does", () => {
  const rows = SHORTCUTS.filter((each) => each.scope === "Whiteboards");
  expect(rows.slice(8, 13).map((each) => each.id)).toEqual([
    "whiteboard-width",
    "whiteboard-tags",
    "whiteboard-chat",
    "whiteboard-trash",
    "whiteboard-fit",
  ]);
  const trash = rows.find((each) => each.id === "whiteboard-trash")!;
  expect(
    "shown" in trash && trash.shown[0].map((key) => keyGlyph(key)),
  ).toEqual(["⌫"]);
});

it("says Quick Capture's keys switch the type", () => {
  expect(shortcut("quick-capture-type").label).toBe(
    "In Quick Capture, switch to Note, Ticket or Document",
  );
});

it("draws arrow keys as arrows, never as their names", () => {
  for (const row of SHORTCUTS.filter((each) => each.scope === "Whiteboards")) {
    const drawn = ("shown" in row ? row.shown : row.keys).flat();
    expect(drawn.join(" "), row.id).not.toMatch(/Arrow/);
  }
});
