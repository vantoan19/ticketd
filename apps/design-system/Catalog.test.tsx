import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { Overview } from "./Catalog";
import { CatalogTheme } from "./theme";

it("keeps the chosen theme when leaving Overview for a story or guide", () => {
  const { rerender } = render(<Overview />);
  const destination = (name: string) =>
    new URL(
      screen.getByRole("link", { name }).getAttribute("href")!,
      document.baseURI,
    ).searchParams;
  expect(destination("Components").get("globals")).toBe("theme:light");
  expect(destination("Foundations").get("path")).toBe(
    "/story/foundations-token-reference--token-reference",
  );
  expect(destination("Components").get("path")).toBe(
    "/docs/components-button--docs",
  );
  rerender(
    <CatalogTheme value="dark">
      <Overview />
    </CatalogTheme>,
  );
  for (const label of [
    "Foundations",
    "Components",
    "Interaction patterns",
    "Product examples",
  ]) {
    expect(destination(label).get("globals")).toBe("theme:dark");
  }
  expect(
    destination("Developers Try a Button and inspect its props").get("path"),
  ).toBe("/story/components-button--primary");
});
