import { composeStories } from "@storybook/react-vite";
import { userEvent } from "storybook/test";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { useState } from "react";
import { CatalogTheme } from "./theme";
import { Comparison, type ComparisonSettings } from "./Comparison";
import { observeDocsTheme, resolveTheme, viewports } from "./preview-settings";
import * as stories from "./Comparison.stories";

afterEach(cleanup);

it("follows system appearance only when selected and offers the review widths", () => {
  expect(resolveTheme("system", true)).toBe("dark");
  expect(resolveTheme("system", false)).toBe("light");
  expect(resolveTheme("light", true)).toBe("light");
  expect(resolveTheme("dark", false)).toBe("dark");
  expect(Object.values(viewports).map(({ styles }) => styles.width)).toEqual([
    "1440px",
    "1280px",
    "1024px",
    "480px",
    "390px",
  ]);
});

it("keeps an embedded preview aligned with its Docs page until unmount", async () => {
  const docs = document.implementation.createHTMLDocument();
  const story = docs.createElement("div");
  story.className = "docs-story";
  const frame = story.appendChild(docs.createElement("iframe"));
  docs.documentElement.dataset.theme = "dark";
  const themes: string[] = [];
  const stop = observeDocsTheme(frame, (theme) => themes.push(theme));
  docs.documentElement.dataset.theme = "light";
  await Promise.resolve();
  stop?.();
  docs.documentElement.dataset.theme = "dark";
  await Promise.resolve();
  expect(themes).toEqual(["dark", "light"]);
});

const { CurrentAndProposed, Alternatives, RecommendedAndUndesirable } =
  composeStories(stories);
it("restores narrow, opposite previews with the same long content from story args", () => {
  render(
    <CatalogTheme value="dark">
      <CurrentAndProposed width={390} opposite content="long" />
    </CatalogTheme>,
  );
  const current = screen.getByRole("region", { name: "Current" });
  const proposed = screen.getByRole("region", { name: "Proposed" });
  expect(current.dataset.themePreview).toBe("dark");
  expect(proposed.dataset.themePreview).toBe("light");
  for (const pane of [current, proposed]) {
    expect(pane.style.width).toBe("390px");
    expect(within(pane).getAllByText(/after a window resize/)).toHaveLength(5);
  }
});

it("identifies the alternatives and labels the counterexample", () => {
  const { unmount } = render(<Alternatives />);
  expect(screen.getByRole("region", { name: "One line" })).toBeTruthy();
  expect(screen.getByRole("region", { name: "Two lines" })).toBeTruthy();
  unmount();
  render(<RecommendedAndUndesirable />);
  expect(screen.getByRole("region", { name: "Recommended" })).toBeTruthy();
  expect(screen.getByRole("region", { name: "Counterexample" })).toBeTruthy();
});

it("moves both panes together, keeps keyboard focus on selection and resets", async () => {
  const user = userEvent.setup();
  function Session() {
    const [args, setArgs] = useState<ComparisonSettings>(
      Alternatives.args as ComparisonSettings,
    );
    return (
      <Comparison
        {...args}
        change={(next) => setArgs({ ...args, ...next })}
        reset={() => setArgs(Alternatives.args as ComparisonSettings)}
      />
    );
  }
  render(<Session />);
  fireEvent.change(screen.getByRole("slider", { name: "Pane width" }), {
    target: { value: "320" },
  });
  fireEvent.click(screen.getByRole("switch", { name: "Opposite themes" }));
  for (const pane of screen.getAllByRole("region"))
    expect(pane.style.width).toBe("320px");
  expect(
    screen.getByRole("region", { name: "Two lines" }).dataset.themePreview,
  ).toBe("dark");
  const panes = screen.getAllByRole("region");
  screen.getByRole("button", { name: "Reset comparison" }).focus();
  await user.tab();
  expect(document.activeElement).toBe(
    within(panes[0]!).getAllByRole("button")[0],
  );
  await user.keyboard("{Enter}");
  expect(document.activeElement).toBe(
    within(panes[0]!).getByRole("button", { pressed: true }),
  );
  for (const pane of panes) {
    expect(
      within(pane).getByRole("button", { pressed: true }).textContent,
    ).toContain("T-DS1");
  }
  fireEvent.click(screen.getByRole("button", { name: "Reset comparison" }));
  expect(screen.queryByRole("button", { pressed: true })).toBeNull();
  expect(
    screen.getByRole("region", { name: "Two lines" }).dataset.themePreview,
  ).toBe("light");
  expect(screen.getByRole("region", { name: "One line" }).style.width).toBe(
    "390px",
  );
});
