import { ChangeReview } from "./ChangeReview";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Overview } from "./Catalog";
import { CatalogTheme, CatalogThemePreference } from "./theme";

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

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
it("searches the local index by task and keeps system mode on approved links and shortcuts", async () => {
  const story = {
    type: "story",
    title: "Components/Button",
    name: "Primary",
    id: "components-button--primary",
    tags: ["canonical", "manifest", "intent-save-changes"],
    importPath: "../desktop/src/components/ui/button.stories.tsx",
  };
  const entries = {
    primary: story,
    draft: {
      ...story,
      id: "draft",
      name: "Draft",
      tags: [...story.tags, "experimental"],
    },
  };
  const fetchIndex = vi
    .fn()
    .mockResolvedValue({ ok: true, json: async () => ({ entries }) });
  vi.stubGlobal("fetch", fetchIndex);
  render(
    <CatalogThemePreference value="system">
      <Overview />
    </CatalogThemePreference>,
  );
  const input = screen.getByRole("searchbox", {
    name: "Search approved examples",
  });
  fireEvent.change(input, { target: { value: "save changes" } });
  const link = await screen.findByRole("link", { name: /Button.*Primary/ });
  expect(link.getAttribute("href")).toContain(
    "components-button--primary&globals=theme:system",
  );
  expect(screen.queryByText("Draft")).toBeNull();
  for (const name of ["Compare", "Coverage", "AI review"]) {
    expect(screen.getByRole("link", { name }).getAttribute("href")).toContain(
      "theme:system",
    );
  }
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.queryByRole("link", { name: /Button.*Primary/ })).toBeNull();
});

it("opens local review evidence with theme-preserving story links and explicit exceptions", async () => {
  render(<ChangeReview />);
  const story = {
    id: "components-button--primary",
    title: "Components/Button",
    name: "Primary",
    status: "canonical",
    url: "https://invalid.example",
  };
  const report = {
    revision: "abc123",
    dirty: true,
    checks: ["Button tests passed"],
    exceptions: ["Temporary spacing exception"],
    changes: [
      { source: "button.tsx", stories: [story], tests: ["button.test.tsx"] },
    ],
  };
  const file = new File([JSON.stringify(report)], "review.json", {
    type: "application/json",
  });
  fireEvent.change(screen.getByLabelText("Open review JSON"), {
    target: { files: [file] },
  });
  expect(await screen.findByText("Temporary spacing exception")).toBeDefined();
  expect(screen.getByText("Button tests passed")).toBeDefined();
  expect(
    screen.getByRole("link", { name: /Button.*Primary/ }).getAttribute("href"),
  ).toBe("./?path=/story/components-button--primary&globals=theme:light");
});
