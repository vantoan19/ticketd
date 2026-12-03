// @vitest-environment jsdom
import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import { TagChoiceIcon } from "./TagChoiceIcon";

function drawn(glyph: string) {
  const { container } = render(
    <TagChoiceIcon icon={{ kind: "builtin", glyph }} />,
  );
  return container.querySelector("svg")?.getAttribute("class") ?? "";
}

test("a built-in tag icon draws its catalog glyph", () => {
  expect(drawn("bug")).toContain("lucide-bug");
  expect(drawn("rocket")).toContain("lucide-rocket");
});

test("a glyph name the catalog doesn't know draws the plain Tag glyph", () => {
  expect(drawn("satellite_dish")).toContain("lucide-tag");
});
