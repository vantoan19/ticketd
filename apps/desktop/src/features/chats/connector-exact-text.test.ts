import { expect, test } from "vitest";
import { exactFields } from "./connector-exact-text";

const exact = (input: unknown) => JSON.stringify(input, null, 2);

test("every value of the input gets its own name, the title first", () => {
  expect(
    exactFields(
      exact({
        parent: { page_id: "1f" },
        pages: [{ title: "Launch notes", content: "Line one\nLine two" }],
        allow_deleting_content: false,
        issueId: "MOR-128",
      }),
    ),
  ).toEqual([
    { label: "Title", value: "Launch notes" },
    { label: "Inside", value: "1f" },
    { label: "Content", value: "Line one\nLine two" },
    { label: "Allow deleting content", value: "false" },
    { label: "Issue ID", value: "MOR-128" },
  ]);
});

test("a nested place and status say what they are", () => {
  expect(
    exactFields(
      exact({
        issue: { id: "1f" },
        title: "Launch notes",
        state: { name: "Done" },
      }),
    ),
  ).toEqual([
    { label: "Title", value: "Launch notes" },
    { label: "Issue ID", value: "1f" },
    { label: "Status", value: "Done" },
  ]);
  expect(exactFields(exact({ team: { key: "APP" } }))).toEqual([
    { label: "Team", value: "APP" },
  ]);
});

test("an issue's fields, its new status and a page's blocks say what they are", () => {
  expect(
    exactFields(
      exact({
        fields: [{ id: "summary", value: "Launch notes" }],
        targetStatus: { name: "Done" },
        edits: [{ name: "deleteNode", localId: "a5e1" }],
      }),
    ),
  ).toEqual([
    { label: "Field", value: "summary" },
    { label: "Value", value: "Launch notes" },
    { label: "Status", value: "Done" },
    { label: "Name", value: "deleteNode" },
    { label: "Block", value: "a5e1" },
  ]);
});

test("repeated names are numbered, and text that looks like another value keeps its quotes", () => {
  expect(
    exactFields(
      exact({
        edits: [
          { old_str: "A", new_str: "" },
          { old_str: "12", new_str: "C" },
        ],
      }),
    ),
  ).toEqual([
    { label: "Old text 1", value: "A" },
    { label: "New text 1", value: '""' },
    { label: "Old text 2", value: '"12"' },
    { label: "New text 2", value: "C" },
  ]);
});

test.each([
  ["plain text", "Launch notes"],
  ["a list of words", '["a"]'],
  ["a number that would lose digits", '{\n  "id": 12345678901234567890\n}'],
  ["a repeated key", '{\n  "id": 1,\n  "id": 2\n}'],
  ["another layout", '{ "id": 1 }'],
])("%s stays as it was sent", (_, text) => {
  expect(exactFields(text)).toBeUndefined();
});
