// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { GraphNodeCard } from "./graph-kit";

afterEach(cleanup);

test("a canvas card names its visible status before the title", () => {
  render(<GraphNodeCard icon={null} meta="Done" title="Review notes" />);
  const card = screen.getByRole("button", { name: "Done Review notes" });
  expect(card.textContent?.trim().replace(/\s+/g, " ")).toBe(
    "Done Review notes",
  );
});
