import { expect, test } from "vitest";
import { changedBlocks, compareMarkdown } from "./compare-passages";

const base = `## Payment

First rule.

Second rule.

## Email

One receipt.`;

test("changes that do not touch are both kept, and the draft wins where both changed", () => {
  const draft = base.replace("First rule.", "First rule, mine.");
  const saved = base
    .replace("First rule.", "First rule, theirs.")
    .replace("One receipt.", "One receipt, by mail.");
  const { passages, merged, same } = compareMarkdown(base, draft, saved);
  expect(passages.map(({ side, name }) => [side, name])).toEqual([
    ["both", "Payment"],
    ["saved", "Email"],
  ]);
  expect(merged).toBe(draft.replace("One receipt.", "One receipt, by mail."));
  expect(same).toBe(0);
});

test("a new part is named by its own heading", () => {
  const saved = `${base}\n\n## Refunds\n\nWithin a week.`;
  const { passages, merged } = compareMarkdown(base, base, saved);
  expect(passages).toEqual([
    {
      side: "saved",
      trail: [],
      name: "Refunds",
      saved: "Within a week.",
      draft: "",
      added: 1,
    },
  ]);
  expect(merged).toBe(saved);
});

test("a blank line inside fenced code does not split it", () => {
  const code = "```\na\n\nb\n```";
  const draft = code.replace("b", "c");
  expect(compareMarkdown(code, draft, code).merged).toBe(draft);
});

test("counts the places where the saved text says something new", () => {
  const before = "One\n\n### Two\n\nThree\n";
  const after = "One, again\n\n### Two\n\nThree more\n\n### Four\n\nFive\n";
  expect(changedBlocks(before, after)).toEqual({
    offsets: [0, 21, 33, 43],
    changes: 3,
  });
});

test("the draft's passages come before the saved text's", () => {
  const draft = base.replace("One receipt.", "One receipt, mine.");
  const saved = base.replace("First rule.", "First rule, theirs.");
  const { passages } = compareMarkdown(base, draft, saved);
  expect(passages.map(({ side }) => side)).toEqual(["draft", "saved"]);
});

test("a renamed heading is shown on both sides", () => {
  const draft = base.replace("## Payment", "## Billing");
  const [passage] = compareMarkdown(base, draft, base).passages;
  expect([passage?.saved, passage?.draft]).toEqual(["Payment", "Billing"]);
});
