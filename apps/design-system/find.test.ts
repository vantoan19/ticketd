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
it("ranks a whole task or component name above related matches and drops removed stories", () => {
  const picker = {
    type: "story",
    id: "components-picker--multiple",
    name: "Multiple",
    title: "Components/Choice list",
    importPath: "../desktop/src/components/ui/choice-list.stories.tsx",
    componentPath: "../desktop/src/components/ui/choice-list.tsx",
    tags: [
      "manifest",
      "canonical",
      "intent-multi-select",
      "intent-searchable-picker",
    ],
  };
  const entries = [
    { ...picker, id: "removed", tags: [...picker.tags, "removed"] },
    picker,
  ];
  for (const query of [
    "ChoiceList",
    "multi select picker",
    "search for multiple choices",
    "choice-list",
  ]) {
    const matches = recommendations(entries, query);
    expect(
      matches.map((result) => result.id),
      query,
    ).toEqual([picker.id]);
    expect(matches[0]).toMatchObject({
      status: "canonical",
      component: "apps/desktop/src/components/ui/choice-list.tsx",
      guidance: "docs/design/components.md",
    });
  }
  expect(recommendations(entries.slice(0, 1), "")).toEqual([]);
});
it("resolves named exports to their current approved family without changing ordinary matches", () => {
  const family = {
    id: "components-fields--controls",
    title: "Components/Forms",
    type: "story",
    name: "Controls",
    importPath: "./fields.stories.tsx",
    tags: ["canonical", "manifest", "intent-fill-form"],
  };
  const entries = [
    family,
    { ...family, id: "old", tags: [...family.tags, "deprecated"] },
  ];
  const parts = [
    "FieldError",
    "GraphNodeCard",
    "DialogContent",
    "SidebarMenuButton",
    "ReturnCrumb",
  ];
  const rows = [
    {
      id: family.id,
      source: "apps/desktop/src/components/ui/field.tsx",
      parts,
    },
    { id: "old", source: "old.tsx", parts },
  ];
  for (const query of [...parts, "field error"]) {
    expect(
      recommendations(entries, query, rows).map((item) => [
        item.id,
        item.component,
      ]),
      query,
    ).toEqual([[family.id, rows[0]!.source]]);
  }
  expect(recommendations(entries, "field", rows)).toEqual(
    recommendations(entries, "field"),
  );
  expect(recommendations(entries.slice(1), "FieldError", rows)).toEqual([]);
});
