import { expect, test } from "vitest";
import { inlineChanges } from "./connector-inline-changes";

const read = (before: string, after: string) =>
  inlineChanges(before, after)
    .map(({ kind, text }) =>
      kind === "removed"
        ? `[-${text}]`
        : kind === "added"
          ? `[+${text}]`
          : text,
    )
    .join("");

test.each([
  ["Launch on Monday", "Launch on Tuesday", "Launch on [-Monday] [+Tuesday]"],
  ["Notify support", "Notify support and sales", "Notify support[+ and sales]"],
  ["", "New", "[+New]"],
  ["Old", "", "[-Old]"],
  // Too little in common to read as one sentence.
  [
    "Ship it on Friday",
    "Wait for the audit",
    "[-Ship it on Friday] [+Wait for the audit]",
  ],
])("“%s” to “%s”", (before, after, shown) => {
  expect(read(before, after)).toBe(shown);
});

test("both texts can be read back from the changes", () => {
  const before = "Photos keep their size.\n\nTurn them by hand  if needed.";
  const after = "Photos keep their size.\nThey turn by themselves, if needed.";
  const changes = inlineChanges(before, after);
  const text = (skip: "added" | "removed") =>
    changes
      .filter(({ kind }) => kind !== skip)
      .map((change) => change.text)
      .join("")
      .replace(/\s+/g, " ");
  expect(text("added")).toBe(before.replace(/\s+/g, " "));
  expect(text("removed")).toBe(after.replace(/\s+/g, " "));
});
