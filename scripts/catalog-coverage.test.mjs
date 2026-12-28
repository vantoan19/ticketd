import assert from "node:assert/strict";
import { test } from "node:test";
import { audit } from "../apps/design-system/audit-catalog.mjs";

const owner = "apps/desktop/src/components/ui/";
const source = owner + "field.stories.tsx";
const story = {
  id: "components-fields--entry",
  title: "Components/Fields",
  name: "Entry",
  type: "story",
  importPath: "../desktop/src/components/ui/field.stories.tsx",
  tags: ["test", "canonical", "manifest", "intent-field", "intent-input"],
};
const docs = {
  ...story,
  id: "components-fields--docs",
  type: "docs",
  tags: [],
};
function fixture() {
  return new Map([
    [
      source,
      'import { Field } from "./field"; import { Input } from "./input"; const form=<Field><Input/></Field>; const description = {component:"Use a label. [Source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/components/ui/field.tsx)"};',
    ],
    [owner + "field.tsx", "export function Field() {}"],
    [owner + "input.tsx", "export function Input() {}"],
    ["apps/desktop/src/styles.css", ":root { --ink: black; }"],
    ["apps/design-system/catalog.css", ".demo {color:var(--ink)}"],
    [
      "apps/design-system/fields.test.tsx",
      'import * as examples from "@/components/ui/field.stories";',
    ],
  ]);
}

test("a composite family covers both of its imported controls and links the test", () => {
  const report = audit([story, docs], fixture(), {});
  assert.deepEqual(report.errors, []);
  assert.deepEqual(report.rows.map((row) => row.label).sort(), [
    "field",
    "input",
  ]);
  assert.equal(report.rows[0].tests[0], "apps/design-system/fields.test.tsx");
});

test("a type-only import, a new component and a missing pattern cannot count as coverage", () => {
  const data = fixture();
  data.set(
    source,
    data.get(source).replace("import { Input }", "import type { Input }"),
  );
  data.set(owner + "slider.tsx", "export function Slider() {}");
  const { errors } = audit([story, docs], data, {
    "Layout Patterns": "reading-surface",
  });
  for (const gap of ["input", "slider", "reading-surface"])
    assert.ok(
      errors.some((message) => message.includes(gap)),
      gap,
    );
});

test("unapproved stories never supply a required example", () => {
  for (const tag of [
    "deprecated",
    "experimental",
    "removed",
    "draft",
    "counterexample",
  ]) {
    const report = audit(
      [{ ...story, tags: [...story.tags, tag] }, docs],
      fixture(),
      {},
    );
    assert.ok(report.errors.some((message) => message.includes("field")));
    assert.equal(report.other.length, 1);
  }
});

test("broken links, stale owners, missing guidance and invalid tokens fail", () => {
  const data = fixture();
  data.delete(owner + "field.tsx");
  data.set("apps/design-system/catalog.css", ".demo { color: var(--missing) }");
  data.set(
    "apps/design-system/Overview.mdx",
    "[Broken](./?path=/story/missing--state)",
  );
  const { errors } = audit(
    [{ ...story, tags: ["canonical", "manifest"] }],
    data,
    {},
  );
  for (const fault of [
    "field.tsx",
    "--missing",
    "missing--state",
    "docs",
    "intent",
  ])
    assert.ok(
      errors.some((message) => message.includes(fault)),
      fault,
    );
});

test("family parts are review signals and types never need their own examples", () => {
  const data = fixture();
  data.set(
    owner + "input.tsx",
    "export function Input() {} export function InputHint() {} export type InputProps={};",
  );
  const report = audit([story, docs], data, {});
  assert.deepEqual(report.errors, []);
  assert.deepEqual(report.rows[1].parts, ["Input", "InputHint"]);
  assert.ok(report.rows[1].review.some((item) => item.includes("InputHint")));
});

test("a deprecated alternative needs a migration path and cannot count as a state", () => {
  const old = {
    ...story,
    id: "components-fields--old",
    name: "Old",
    tags: ["deprecated"],
  };
  const report = audit([story, old, docs], fixture(), {});
  assert.ok(report.errors.some((item) => item.includes("migration")));
  assert.deepEqual(report.rows[0].states, [{ name: story.name, id: story.id }]);
});

test("the inventory records approval and baseline states for all indexed stories", () => {
  const variant = {
    ...story,
    id: "components-fields--disabled",
    name: "Disabled",
    tags: ["test"],
  };
  const experiment = {
    ...story,
    id: "components-fields--draft",
    name: "Draft",
    tags: ["experimental"],
  };
  const report = audit([story, variant, experiment, docs], fixture(), {});
  assert.deepEqual(
    report.stories.map(({ id, name, approved }) => ({ id, name, approved })),
    [
      { id: story.id, name: "Entry", approved: true },
      { id: variant.id, name: "Disabled", approved: false },
      { id: experiment.id, name: "Draft", approved: false },
    ],
  );
});

test("Autodocs requires guidance and internal helpers are excluded", () => {
  const data = fixture();
  data.set(source, data.get(source).replace("description", "unused"));
  data.set(owner + "helpers.tsx", "export function useList() {}");
  const report = audit([story, docs], data, {});
  assert.ok(report.errors.some((item) => item.includes("missing guidance")));
  assert.equal(report.rows.length, 2);
});
