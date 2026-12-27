import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  rmdirSync,
} from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { before, test } from "node:test";
import { catalogAudit } from "../apps/design-system/audit-catalog.mjs";
import { recommendations } from "../apps/design-system/find.ts";

const root = new URL("../", import.meta.url);
const catalog = new URL("apps/design-system/", root);
let find;
let reviewOnly;
let findWithChoiceListCoverage;

before(() => {
  const require = createRequire(catalog);
  const storybook = require.resolve("storybook/package.json");
  const { bin } = JSON.parse(readFileSync(storybook, "utf8"));
  const temp = mkdtempSync(join(tmpdir(), "ticketd-catalog-lookup-"));
  const index = join(temp, "index.json");
  try {
    execFileSync(
      process.execPath,
      [
        join(dirname(storybook), bin),
        "index",
        "--disable-telemetry",
        "--loglevel",
        "error",
        "--output-file",
        index,
      ],
      { cwd: catalog },
    );
    const entries = Object.values(
      JSON.parse(readFileSync(index, "utf8")).entries,
    );
    const { rows, other } = catalogAudit(entries);
    reviewOnly = other;
    find = (query) => recommendations(entries, query, rows);
    const usageRows = rows.map((row) =>
      row.source === "apps/desktop/src/components/ui/desktop-icon.tsx"
        ? { ...row, id: "components-choice-list--multiple" }
        : row,
    );
    findWithChoiceListCoverage = (query) =>
      recommendations(entries, query, usageRows);
  } finally {
    rmSync(index, { force: true });
    rmdirSync(temp);
  }
});

for (const [query, id, component, check] of [
  [
    "choose a project",
    "product-components-project-picker--project",
    "apps/desktop/src/features/tickets/DraftPropertyPicker.tsx",
    "apps/design-system/RecordPickers.test.tsx",
  ],
  [
    "project picker",
    "product-components-project-picker--project",
    "apps/desktop/src/features/tickets/DraftPropertyPicker.tsx",
    "apps/design-system/RecordPickers.test.tsx",
  ],
  [
    "ticket row",
    "product-components-ticket-rows--list",
    "apps/desktop/src/features/tickets/TicketList.tsx",
    "apps/desktop/src/features/tickets/TicketList.test.tsx",
  ],
  [
    "Blocked by",
    "product-components-ticket-picker--blockers",
    "apps/desktop/src/features/tickets/DraftPropertyPicker.tsx",
    "apps/desktop/src/features/tickets/CreateTicketDialog.test.tsx",
  ],
  [
    "DesktopIcon",
    "components-icons--sizes-and-names",
    "apps/desktop/src/components/ui/desktop-icon.tsx",
    "apps/design-system/Icons.test.tsx",
  ],
]) {
  test(`find ${query} leads to its approved example, source and check`, () => {
    const [first] = find(query);
    assert.equal(first?.id, id);
    assert.equal(first.component, component);
    assert.ok(first.checks.includes(check));
    for (const file of [first.story, first.component, ...first.checks]) {
      assert.ok(existsSync(new URL(file, root)), file);
    }
  });
}

test("find DesktopIcon keeps Choice List as usage context", () => {
  for (const lookup of [find, findWithChoiceListCoverage]) {
    const [primary, usage] = lookup("DesktopIcon");
    assert.equal(primary?.id, "components-icons--sizes-and-names");
    assert.equal(usage?.id, "components-choice-list--multiple");
    assert.match(usage.description, /desktop icon in a choice list/);
    assert.equal(
      usage.component,
      "apps/desktop/src/components/ui/choice-list.tsx",
    );
  }
});

test("find add evidence offers distinct approved Ticket and Plan forms", () => {
  const matches = find("add evidence").slice(0, 2);
  assert.deepEqual(matches.map(({ id }) => id).sort(), [
    "product-components-evidence--plan-form",
    "product-components-evidence--ticket-form",
  ]);
  for (const [owner, component, check] of [
    [
      "Ticket",
      "apps/desktop/src/features/tickets/Evidence.tsx",
      "apps/desktop/src/features/tickets/Evidence.test.tsx",
    ],
    [
      "Plan",
      "apps/desktop/src/features/plans/record/PlanEvidence.tsx",
      "apps/desktop/src/features/plans/record/PlanRecordColumn.test.tsx",
    ],
  ]) {
    const result = matches.find(({ name }) => name.includes(owner));
    assert.equal(result?.component, component);
    assert.ok(result.checks.includes(check));
    for (const file of [result.story, result.component, ...result.checks]) {
      assert.ok(existsSync(new URL(file, root)), file);
    }
    assert.equal(find(`add ${owner} evidence`)[0]?.id, result.id);
  }
});

test("find keeps Save and Compare and excludes review-only entries", () => {
  assert.deepEqual(
    find("save changes").map(({ id }) => id),
    ["components-button--primary"],
  );
  assert.deepEqual(
    find("compare").map(({ id }) => id),
    ["scenario-patterns-compare--alternatives"],
  );
  const ids = new Set(find("").map(({ id }) => id));
  assert.ok(reviewOnly.length > 0);
  for (const { id } of reviewOnly) assert.ok(!ids.has(id), id);
});
