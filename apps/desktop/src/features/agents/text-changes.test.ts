import { expect, test } from "vitest";
import { textChanges } from "@/features/agents/text-changes";

test.each([
  [
    "a sentence added to a paragraph",
    "Be brief. Cite it.",
    "Be brief. Cite it. Check totals.",
    [
      { kind: "same", text: "Be brief. Cite it." },
      { kind: "added", text: "Check totals." },
    ],
  ],
  [
    "a line replaced between two kept ones",
    "One.\nGuess.\nThree.",
    "One.\nAsk.\nThree.",
    [
      { kind: "same", text: "One." },
      { kind: "removed", text: "Guess." },
      { kind: "added", text: "Ask." },
      { kind: "same", text: "Three." },
    ],
  ],
  ["a first value", "", "Scout", [{ kind: "added", text: "Scout" }]],
])("%s", (_, before, after, expected) => {
  expect(textChanges(before, after)).toEqual(expected);
});
