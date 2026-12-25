import { expect, it } from "vitest";
import { noteBlocks } from "./note-blocks";

it("draws pictures on top and one block for each written line", () => {
  expect(
    noteBlocks(
      "**For the studio sale**\n- Cash and `card`\n\nSee [the list](ticketd://document/d1)\n\n![two \\[boats\\]](ticketd://attachment/w/a)",
    ),
  ).toEqual({
    pictures: [{ alt: "two [boats]", uri: "ticketd://attachment/w/a" }],
    blocks: [
      {
        kind: "heading",
        runs: [{ kind: "text", text: "For the studio sale" }],
      },
      {
        kind: "item",
        runs: [
          { kind: "text", text: "Cash and " },
          { kind: "code", text: "card" },
        ],
      },
      {
        kind: "line",
        runs: [
          { kind: "text", text: "See " },
          { kind: "link", text: "the list" },
        ],
      },
    ],
  });
});
