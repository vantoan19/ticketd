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
