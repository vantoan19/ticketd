import assert from "node:assert/strict";
import { test } from "node:test";
import { audit } from "../apps/design-system/audit-catalog.mjs";

const desktop = "apps/desktop/src/";
const ui = desktop + "components/ui/";
const storyPath = ui + "button.stories.tsx";
const button = ui + "button.tsx";
const main = desktop + "main.tsx";
const app = desktop + "features/tickets/Tickets.tsx";
const story = {
  id: "components-button--primary",
  title: "Components/Button",
  name: "Primary",
  type: "story",
  importPath: "../desktop/src/components/ui/button.stories.tsx",
  tags: ["test", "canonical", "manifest", "intent-button"],
};
const entries = [
  story,
  { ...story, id: "components-button--docs", type: "docs", tags: [] },
];

test("the catalog inventory traces the checkout and restores exactly after temporary edits", () => {
  const files = new Map([
    [main, 'void import("./features/tickets/Tickets");'],
    [
      app,
      'import { Button } from "@/components/ui/button"; export const Tickets = () => <Button />;',
    ],
    [button, "export function Button() { return <button />; }"],
    [
      storyPath,
      'import { Button } from "./button"; const description = {component:"Use Button."};',
    ],
    [ui + "button.test.tsx", 'import { Button } from "./button";'],
    [
      desktop + "styles.css",
      ':root { --paper: white; } :root[data-theme="dark"] { --paper: black; } @theme inline { --color-paper: var(--paper); } @media (width < 480px) { :root { --paper: cream; --local-gutter: 12px; } }',
    ],
    [
      desktop + "assets/icons/icons.json",
      '{"File":"svg/File.svg","Document":"svg/File.svg"}',
    ],
    [
      desktop + "components/layout/WorkspaceSidebar.tsx",
      'export type View = "projects" | "archived-projects";',
    ],
  ]);
  const run = (index = entries) =>
    audit(index, files, {}, undefined, {
      revision: "fixture-revision",
      dirty: false,
    });
  const baseline = run().inventory;
  const family = (report) =>
    report.sharedFamilies.find((row) => row.source === button);
  assert.equal(baseline.revision, "fixture-revision");
  assert.deepEqual(
    baseline.levels.map(({ level }) => level),
    [0, 1, 2, 3, 4, 5],
  );
  assert.deepEqual(baseline.levels[0].tokens, [
    { name: "--paper", light: "white", dark: "black" },
  ]);
  assert.equal(baseline.levels[0].icons[0].aliases[0], "Document");
  assert.deepEqual(
    family(baseline).directImporters.map(({ source }) => source),
    [app],
  );
  assert.ok(family(baseline).indirectConsumers.includes(main));
  assert.ok(
    family(baseline).checks.directTests.includes(ui + "button.test.tsx"),
  );
  assert.equal(family(baseline).example.id, story.id);
  assert.deepEqual(family(baseline).parts, ["Button"]);
  assert.deepEqual(baseline.destinations.families, ["projects"]);
  assert.deepEqual(baseline.destinations.archiveScopes, ["archived-projects"]);

  const original = files.get(button);
  files.set(button, original + " export const NewPart = () => <span />;");
  assert.deepEqual(family(run().inventory).parts, ["Button", "NewPart"]);
  assert.ok(
    run().inventory.cleanup.apparentlyUnusedExports.some(
      ({ source, name }) => source === button && name === "NewPart",
    ),
  );
  files.set(button, original);

  const barrel = ui + "barrel.tsx";
  files.set(barrel, 'export { Button as PrimaryButton } from "./button";');
  const originalApp = files.get(app);
  files.set(
    app,
    originalApp.replace(
      'Button } from "@/components/ui/button"',
      'PrimaryButton as Button } from "@/components/ui/barrel"',
    ),
  );
  const reexport = run();
  assert.equal(reexport.rows.length, 1);
  assert.equal(reexport.inventory.sharedFamilies.length, 1);
  assert.deepEqual(
    reexport.inventory.reexports.find(({ source }) => source === barrel)
      .exports,
    [{ from: button, imported: "Button", exported: "PrimaryButton" }],
  );
  assert.deepEqual(family(reexport.inventory).directImporters, [
    { source: barrel, kind: "re-export", names: ["Button"] },
  ]);
  assert.ok(family(reexport.inventory).indirectConsumers.includes(app));
  files.delete(barrel);
  files.set(app, originalApp);

  const missing = run(entries.slice(1));
  assert.ok(
    missing.errors.some((error) =>
      error.includes("missing approved example for button"),
    ),
  );
  assert.ok(
    family(missing.inventory).gaps.some(
      ({ owner, reason }) => owner && reason.includes("approved example"),
    ),
  );
  assert.deepEqual(run().inventory, baseline);
});

test("the inventory recommends the approved Ticket status example and reports when it is unavailable", () => {
  const source = desktop + "features/tickets/StatusIcon.tsx";
  const storySource = source.replace(".tsx", ".stories.tsx");
  const unrelated = "../desktop/src/components/ui/button.stories.tsx";
  const files = new Map([
    [main, 'import "./features/tickets/StatusIcon";'],
    [source, "export function StatusIcon() { return <svg />; }"],
    [storySource, 'import { StatusIcon } from "./StatusIcon";'],
    [storyPath, 'import { Button } from "./button";'],
  ]);
  const comparison = {
    ...story,
    id: "product-components-status--comparison",
    title: "Product Components/Status",
    importPath: `../desktop/src/${storySource.slice(desktop.length)}`,
  };
  const lookup = (index) =>
    audit(index, files, {}, undefined, {}).inventory.components.find((row) =>
      row.parts.includes("StatusIcon"),
    );

  const reviewed = lookup([comparison]);
  assert.equal(reviewed.owner, "features/tickets");
  assert.equal(reviewed.level, 3);
  assert.match(reviewed.responsibility, /Ticket status/i);
  assert.equal(reviewed.example.source, storySource);
  assert.match(reviewed.selectionGuidance, /PlanRing/);
  assert.equal(
    lookup([{ ...comparison, importPath: unrelated }]).example,
    null,
  );
  for (const tag of ["deprecated", "experimental", "counterexample"]) {
    const excluded = lookup([
      { ...comparison, tags: [...comparison.tags, tag] },
      { ...comparison, id: "product-components-status--other" },
    ]);
    assert.equal(excluded.example, null, tag);
    assert.match(excluded.gaps[0].reason, /approved example/i, tag);
  }
});
