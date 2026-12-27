import { expect, it } from "vitest";
import { keyGlyph, SHORTCUTS } from "@/lib/shortcuts";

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
