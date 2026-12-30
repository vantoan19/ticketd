import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

// Guards the type scale in DESIGN.md section 3: 12 caption, 13 controls and details,
// 14 rows, 15 Chat and Documents, 13 mono code, 24 titles, and 26 or 28 entry headings.

const srcDir = join(__dirname, "..");

function filesUnder(dir: string, extension: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return filesUnder(path, extension);
    return path.endsWith(extension) && !path.includes(".test.") ? [path] : [];
  });
}

const ALLOWED_SIZES = new Set([
  "12px",
  "14px",
  "16px",
  "24px",
  "32px",
  "inherit",
  "0", // hides a label so only the icon shows
]);

describe("type scale", () => {
  it("uses only scale font sizes in CSS", () => {
    const offenders: string[] = [];
    for (const file of filesUnder(srcDir, ".css")) {
      const css = readFileSync(file, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
      for (const rule of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
        const selector = rule[1] ?? "";
        const body = rule[2] ?? "";
        const size = body.match(/font-size:\s*([^;]+);/)?.[1]?.trim();
        if (
          !size ||
          size.startsWith("var(--text-") ||
          ALLOWED_SIZES.has(size)
        ) {
          continue;
        }
        const isCode =
          size === "13px" &&
          (/font-family:[^;]*mono/.test(body) ||
            /\b(code|pre)\b/.test(selector));
        // The notes drawn small on a Whiteboard's card are a picture of the board.
        if (selector.trim() === ".wb-pn" && size === "10px") continue;
        if (!isCode) {
          offenders.push(`${file}: ${selector.trim()} { font-size: ${size} }`);
        }
      }
    }
    expect(offenders).toEqual([]);
  });

  it("defines the scale tokens with the DESIGN.md sizes", () => {
    const css = readFileSync(join(srcDir, "styles.css"), "utf8");
    for (const token of [
      "--text-caption: 12px",
      "--text-ui: 13px",
      "--text-ui-line: 18px",
      "--text-row: 14px",
      "--text-row-line: 20px",
      "--text-body: 14px",
      "--text-body-line: 23px",
      "--text-conversation: 15px",
      "--text-conversation-line: 22px",
      "--text-entry: 26px",
      "--text-entry-line: 34px",
      "--text-hero: 28px",
      "--text-hero-line: 36px",
      "--text-code: 13px",
      "--text-diff: 12px",
      "--text-diff-line: 21px",
      "--text-preview: var(--text-code)",
      "--text-preview-line: 18px",
      "--text-reading: 16px",
      "--text-reading-line: 24px",
      "--text-doc: 15px",
      "--text-doc-line: 25px",
      "--text-ticket-title: var(--text-title)",
      "--text-ticket-title-line: var(--text-title-line)",
      "--text-ticket-title-compact: 20px",
      "--text-ticket-title-compact-line: 28px",
      "--text-ticket-report: var(--text-body)",
      "--text-ticket-report-line: var(--text-body-line)",
      "--text-doc-title: var(--text-hero)",
      "--text-doc-title-line: var(--text-hero-line)",
      "--text-section-line: 40px",
      "--text-title: 24px",
      "--text-section: 32px",
    ]) {
      expect(css).toContain(token);
    }
  });

  it("avoids off-scale Tailwind text sizes in components", () => {
    const offenders: string[] = [];
    for (const file of filesUnder(srcDir, ".tsx")) {
      const source = readFileSync(file, "utf8");
      const pattern =
        /(?<![\w-])(?:[\w[\]=-]+:)*text-(base|lg|xl|[3-9]xl)(?![\w-])/g;
      for (const match of source.matchAll(pattern)) {
        offenders.push(`${file}: ${match[0]}`);
      }
    }
    expect(offenders).toEqual([]);
  });
});
