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
