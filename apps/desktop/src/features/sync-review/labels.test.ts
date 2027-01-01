import { expect, test } from "vitest";
import { conflictLabel } from "./labels";

test("a field inside an automatic Plan event is labelled as one", () => {
  expect(
    conflictLabel(
      "plan",
      {
        field: "event-1:from_value",
        section: { kind: "plan_event", reported_at: null, name: null },
      },
      new Date(),
    ),
  ).toBe("Plan event: from value");
});

test("a field inside an Artifact version is labelled as one", () => {
  expect(
    conflictLabel(
      "artifact",
      {
        field: "version-1:primary",
        section: { kind: "artifact_version", reported_at: null, name: null },
      },
      new Date(),
    ),
  ).toBe("Artifact version: primary");
});

test("a discussion's passage and comments are named in review", () => {
  const now = new Date();
  expect(
    conflictLabel("discussion", { field: "anchor", section: null }, now),
  ).toBe("Passage");
  expect(
    conflictLabel(
      "discussion",
      {
        field: "comment-1:body",
        section: { kind: "comment", reported_at: null, name: null },
      },
      now,
    ),
  ).toBe("Comment: text");
});

test("a competing Ticket Type assignment names the field in Needs review", () => {
  expect(
    conflictLabel("ticket", { field: "type", section: null }, new Date()),
  ).toBe("Ticket type");
});
