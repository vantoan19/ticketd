// @vitest-environment jsdom
import { render } from "@testing-library/react";
import { expect, test } from "vitest";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import { TagChoiceIcon } from "./TagChoiceIcon";

function drawn(glyph: string) {
  const { container } = render(
    <TagChoiceIcon icon={{ kind: "builtin", glyph }} />,
  );
  return container.querySelector("svg")?.innerHTML;
}

function approved(name: DesktopIconName) {
  const { container } = render(<DesktopIcon name={name} />);
  return container.querySelector("svg")!.innerHTML;
}

test("a built-in tag icon draws its catalog glyph", () => {
  expect(drawn("bug")).toBe(approved("Bug"));
  expect(drawn("rocket")).toBe(approved("Rocket"));
});

test("a glyph name the catalog doesn't know draws the plain Tag glyph", () => {
  expect(drawn("satellite_dish")).toBe(approved("Tag"));
});
