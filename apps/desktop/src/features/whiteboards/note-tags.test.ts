import { expect, it } from "vitest";
import { cutHash, hashAt, hashOptions, type NoteTagChoice } from "./note-tags";

const tags: NoteTagChoice[] = ["paper", "packaging", "bug"].map((name) => ({
  name,
  color: "neutral",
  grouped: name === "bug",
  used: false,
}));
const names = (query: string, have: string[] = []) =>
  hashOptions(query, tags, have).map(
    (option) => `${option.create ? "new " : ""}${option.name}`,
  );

it("opens only for the # word being typed", () => {
  expect(hashAt("80 g sheet #pa")).toBe("pa");
  expect(hashAt("#")).toBe("");
  for (const text of ["Order #204", "a#b", "#pa done", "# Heading"])
    expect(hashAt(text)).toBeNull();
});

it("offers ungrouped tags the note lacks, then a new one", () => {
  expect(names("pa")).toEqual(["paper", "packaging", "new pa"]);
  expect(names("pa", ["paper"])).toEqual(["packaging", "new pa"]);
  expect(names("paper")).toEqual(["paper"]);
  // A grouped tag's name is neither offered nor made again.
  expect(names("bug")).toEqual([]);
});

it("takes back only the typed word", () => {
  expect(cutHash("sheet #pa", 9, "pa").text).toBe("sheet");
  expect(cutHash("#pa first, #pa", 3, "pa").text).toBe(" first, #pa");
});
