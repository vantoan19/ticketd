import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

// jsdom has no layout: these read the stylesheet for the rules the reader's geometry rests on.
const css = readFileSync(join(__dirname, "documents.css"), "utf8");
/** The bodies of every rule that has exactly this selector, one after another. */
const rule = (selector: string) => {
  const bodies: string[] = [];
  for (let at = css.indexOf(`${selector} {`); at >= 0;) {
    bodies.push(css.slice(at, css.indexOf("}", at)));
    at = css.indexOf(`${selector} {`, at + 1);
  }
  expect(bodies.length, `${selector} has a rule`).toBeGreaterThan(0);
  return bodies.join("\n");
};

it("sets the reader's rail beside the scrolling page and centres the column in what is left", () => {
  expect(rule(".document-rail")).toContain("position: absolute");
  expect(rule(".document-rail")).toContain("width: 300px");
  expect(css).toContain("padding-right: calc(32px + var(--rail-width))");
});

it("keeps 72px between the text and the ticks' hover area, which ends 12px from the edge", () => {
  // The hover area is 36px wide: 12 + 36 + 24 clear = 72.
  expect(rule(".document-outline")).toContain(
    "right: calc(22px - var(--outline-hit))",
  );
});

it("keeps a folded row on one line: only the group name sets a wrap mode, never the folded summary or the page", () => {
  // `text-wrap` is a shorthand that also sets text-wrap-mode, which would cancel the row's nowrap.
  expect(rule(".markdown-document .folded-summary")).not.toContain("text-wrap");
  expect(rule(".context-view-wrapper > .cgraph-page")).not.toContain(
    "text-wrap",
  );
  expect(css.match(/text-wrap:/g)).toHaveLength(1);
  expect(rule(".documents-group-name")).toContain("text-wrap: wrap");
  expect(
    rule(
      ".document-workspace .document-body .markdown-document > [data-folded]",
    ),
  ).toContain("white-space: nowrap");
});

it("shortens the Plan's name first, then the title, and never the slash", () => {
  expect(rule(".document-bar .document-plan-crumb")).toMatch(
    /flex: 0 1000 auto/,
  );
  const name = rule(".document-plan-crumb-name");
  expect(name).toContain("overflow: hidden");
  expect(name).toContain("text-overflow: ellipsis");
  expect(rule(".document-crumb-title")).toContain("text-overflow: ellipsis");
  expect(rule(".document-crumb-sep")).toContain("flex: none");
});

it("shrinks the return button within its crumb when its label and the title compete for room", () => {
  expect(rule(".document-bar .document-return .ui-button")).toMatch(
    /flex: 0 1 auto/,
  );
  expect(rule(".document-return .document-crumb-name")).toContain(
    "text-overflow: ellipsis",
  );
});

it("scrolls the Documents list under its header, which spans the pane", () => {
  expect(rule(".documents-list-view")).toContain("overflow: hidden");
  expect(rule(".documents-list-body")).toContain("overflow-y: scroll");
});
