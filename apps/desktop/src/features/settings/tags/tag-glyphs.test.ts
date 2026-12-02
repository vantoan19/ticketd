import { expect, test } from "vitest";
import { tagGlyph, tagGlyphs } from "./tag-glyphs";

test("the catalog has 96 uniquely named glyphs, each with a snake_case name, label, category and keywords", () => {
  const names = tagGlyphs.map((glyph) => glyph.name);
  expect(tagGlyphs).toHaveLength(96);
  expect(names.filter((name, i) => names.indexOf(name) !== i)).toEqual([]);
  for (const glyph of tagGlyphs) {
    expect(glyph.name).toMatch(/^[a-z0-9_]{1,64}$/);
    expect(glyph.label.trim(), glyph.name).not.toBe("");
    expect(glyph.category.trim(), glyph.name).not.toBe("");
    expect(glyph.keywords.length, glyph.name).toBeGreaterThan(0);
    expect(
      glyph.keywords.every((word) => word.trim() !== ""),
      glyph.name,
    ).toBe(true);
    expect(glyph.icon, glyph.name).toBeTruthy();
  }
});

test("the five names stored before the catalog stay in it", () => {
  for (const name of [
    "bug",
    "pen_tool",
    "sparkles",
    "flask_conical",
    "wrench",
  ]) {
    expect(tagGlyph(name)?.name).toBe(name);
  }
  expect(tagGlyph("satellite_dish")).toBeUndefined();
});
