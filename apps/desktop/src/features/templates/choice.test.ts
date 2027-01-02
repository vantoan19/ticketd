import { expect, test } from "vitest";
import { followsLine } from "./choice";
import { readTemplate } from "./template-file";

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
