import { expect, it } from "vitest";
import { recommendations } from "./find";

it("recommends the approved example for a task or component, excluding lookalikes", () => {
  const primary = {
    type: "story",
    title: "Components/Button",
    name: "Primary",
    id: "components-button--primary",
    importPath: "../desktop/src/components/ui/button.stories.tsx",
    tags: [
      "manifest",
      "canonical",
      "intent-save-changes",
      "intent-submit-form",
    ],
  };
  const entries = [
    primary,
    { ...primary, id: "unapproved", tags: [] },
    { ...primary, id: "draft", tags: ["manifest", "intent-save-changes"] },
    { ...primary, id: "hidden", tags: ["canonical"] },
    { ...primary, type: "docs" },
    ...["counterexample", "experimental", "deprecated"].map((tag) => ({
      ...primary,
      id: tag,
      tags: [...primary.tags, tag],
    })),
  ];
  for (const query of [
    '"save changes"',
    "save changes",
    "submit form",
    "Button",
  ]) {
    expect(
      recommendations(entries, query).map((example) => example.id),
    ).toEqual(["components-button--primary"]);
  }
  expect(recommendations(entries, "delete")).toEqual([]);
});
