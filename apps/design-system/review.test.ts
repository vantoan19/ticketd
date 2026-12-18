import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, it } from "vitest";
import { affected } from "./review";

it("links changed modules through local re-exports to stories and tests, and recomputes on removal", () => {
  const root = mkdtempSync(join(tmpdir(), "catalog-"));
  try {
    const desktop = join(root, "apps/desktop/src");
    const catalog = join(root, "apps/design-system");
    mkdirSync(desktop, { recursive: true });
    mkdirSync(catalog, { recursive: true });
    writeFileSync(join(desktop, "Bar.tsx"), "export const Bar=1");
    writeFileSync(join(desktop, "index.ts"), 'export {Bar} from "./Bar"');
    writeFileSync(
      join(catalog, "Edit.stories.tsx"),
      'import {Bar} from "@/index"',
    );
    writeFileSync(
      join(catalog, "Edit.test.tsx"),
      'import * as edit from "./Edit.stories"',
    );
    const story = {
      id: "edit--save",
      story: "apps/design-system/Edit.stories.tsx",
      title: "Edit",
      name: "Save",
      status: "canonical",
    };
    const path = "apps/desktop/src/Bar.tsx";
    const [group] = affected(root, [path], [story]);
    expect(group).toMatchObject({
      source: path,
      stories: [story],
      tests: ["apps/design-system/Edit.test.tsx"],
    });
    writeFileSync(join(catalog, "Edit.stories.tsx"), "export const Save = {}");
    expect(affected(root, [path], [story])[0]?.stories).toEqual([]);
    expect(() => affected(root, ["../external"], [story])).toThrow();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
