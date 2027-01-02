import { expect, test } from "vitest";
import { carry, changesBetween, takeFrom, type Json } from "./merge";

const before = {
  name: "Fixes",
  types: [{ name: "Bug", fields: ["Severity"] }],
  workflows: [
    {
      name: "Bug Fixing",
      steps: [
        { name: "Triage", kind: "Todo" },
        { name: "Done", kind: "Done" },
      ],
    },
  ],
};
const after = {
  name: "Fixes",
  types: [
    { name: "Bug", fields: ["Severity", "Environment"] },
    { name: "Task" },
  ],
  workflows: [
    {
      name: "Bug Fixing",
      steps: [
        { name: "Triage", kind: "Todo" },
        { name: "Ready", kind: "Todo" },
        { name: "Done", kind: "Done" },
      ],
    },
  ],
};

test("each part that changed is listed once, by its name", () => {
  expect(changesBetween(before, after).map(({ label }) => label)).toEqual([
    "Bug · Environment",
    "Task",
    "Bug Fixing · Ready",
  ]);
});

test("taking one change back leaves the others, and all give the old draft", () => {
  const changes = changesBetween(before, after);
  const one = takeFrom(after, before, changes[2]!);
  expect(changesBetween(before, one).map(({ label }) => label)).toEqual([
    "Bug · Environment",
    "Task",
  ]);
  const all = changes.reduce<Json>(
    (draft, change) => takeFrom(draft, before, change),
    after,
  );
  expect(all).toEqual(before);
});

test("your unsaved change is made again in a newer draft, and wins", () => {
  const mine = {
    ...before,
    name: "Mine",
    types: [{ name: "Bug", fields: ["Severity"], about: "A defect" }],
  };
  expect(carry(after, before, mine, true)).toEqual({
    ...after,
    name: "Mine",
    types: [
      {
        name: "Bug",
        fields: ["Severity", "Environment"],
        about: "A defect",
      },
      { name: "Task" },
    ],
  });
});

test("what you change in a part the Chat added stays one of its changes", () => {
  const edited = structuredClone(after);
  edited.types[1] = { name: "Task", about: "Mine" } as (typeof edited.types)[0];
  expect(carry(before, after, edited, false)).toEqual(before);
});

test("a new field and its place on a type are one change, and go together", () => {
  const added = {
    ...before,
    types: [{ name: "Bug", fields: ["Severity", "Environment"] }],
    fields: [{ name: "Environment", type: "single" }],
    examples: [{ title: "Export", fields: { Environment: "Staging" } }],
  };
  const was = { ...before, examples: [{ title: "Export", fields: {} }] };
  const changes = changesBetween(was, added);
  expect(changes.map(({ label }) => label)).toEqual(["Bug · Environment"]);
  expect(takeFrom(added, was, changes[0]!)).toEqual({ ...was, fields: [] });
});
