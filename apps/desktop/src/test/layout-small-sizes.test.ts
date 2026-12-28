import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

// Rules the live verification found broken at small sizes (860x700, the folded
// rail). jsdom has no layout, so each rule is asserted where it is written.
const src = (...parts: string[]) =>
  readFileSync(join(__dirname, "..", ...parts), "utf8");

it("the Ticket sources list uses Settings rows that wrap long labels", () => {
  const page = src("features", "settings", "pages", "SourcesPage.tsx");
  const layout = src("features", "settings", "layout", "settings-layout.css");
  expect(page).toMatch(/<SettingsList footerTone="recessed">/);
  expect(page).toMatch(/<SettingsRow/);
  expect(layout).toMatch(
    /\.settings-list-row-main\s*\{[^}]*overflow-wrap: anywhere;/,
  );
});

it("a long command argument wraps inside its box without horizontal scrolling", () => {
  const code = src("components", "ui", "command-block.tsx");
  expect(code).toMatch(/wrap-anywhere/);
  expect(code).not.toMatch(/overflow-x-auto|whitespace-nowrap/);
});

it("a restore point's time stays on one line", () => {
  expect(src("features", "settings", "pages", "BackupsSection.tsx")).toMatch(
    /whitespace-nowrap">\{when\}/,
  );
});
