import { expect, test } from "vitest";

import type { TemplatePreview } from "./api";
import { dialogRows, followsLine } from "./choice";
import { readTemplate, type Template } from "./template-file";

const template = readTemplate(
  JSON.stringify({
    ticketd: "template",
    name: "DevOps",
    author: "ticketd",
    types: [
      { name: "Release", workflow: "Release Readiness" },
      { name: "Bug", workflow: "Bug Fixing" },
      { name: "Note" },
    ],
  }),
);

test("the ready page says what a type follows in the Project and elsewhere", () => {
  expect(followsLine(template, "Mori", ["Release"], [])).toBe(
    "Release is a new type for everyone. In Mori it follows Release Readiness, everywhere else Everyday.",
  );
  expect(
    followsLine(
      template,
      "Mori",
      ["Release"],
      [{ name: "Bug", elsewhere: "Triage" }],
    ),
  ).toBe(
    "Release is a new type for everyone. In Mori, Release follows Release Readiness, everywhere else Everyday. In Mori, Bug follows Bug Fixing, everywhere else Triage.",
  );
});

test("nothing is said where a type follows the same workflow everywhere", () => {
  expect(followsLine(template, "Mori", ["Note"], [])).toBeNull();
  expect(
    followsLine(
      template,
      "Mori",
      [],
      [{ name: "Bug", elsewhere: "Bug Fixing" }],
    ),
  ).toBeNull();
});

test("says which topic keeps the words already written here", () => {
  const preview = {
    added: [],
    existing: [],
    unavailable: [
      {
        part: "instructions",
        name: "Evidence",
        detail: { topic: "evidence", title: "Instructions for evidence" },
      },
    ],
  } as unknown as TemplatePreview;
  const empty = {
    data: { types: [], workflows: [], agents: [] },
  } as unknown as Template;

  expect(dialogRows(preview, empty)).toEqual([
    {
      part: "instructions",
      label: "Instructions",
      added: "",
      names: [],
      notes: ["Your instructions for evidence keep their own text."],
    },
  ]);
});

test("words for every ticket that only the new types read say so", () => {
  const preview = {
    added: [
      {
        part: "instructions",
        name: "Agent guide",
        detail: { ticket_types: ["Release"], body: "A person publishes." },
      },
    ],
    existing: [],
    unavailable: [],
    conflicts: [],
  } as unknown as TemplatePreview;

  expect(dialogRows(preview, template).map(({ added }) => added)).toEqual([
    "Agent guide for the new types",
  ]);
});
