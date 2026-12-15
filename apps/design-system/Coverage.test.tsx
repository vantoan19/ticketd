import { fireEvent, render, screen } from "@testing-library/react";
import { test, expect } from "vitest";
import { Coverage } from "./Coverage";

test("inspect family states, follow the checks and filter the inventory", () => {
  const row = {
    section: "Shared UI",
    label: "field",
    id: "fields--default",
    source: "field.tsx",
    docs: "fields--docs",
    states: [
      { id: "fields--default", name: "Entry" },
      { id: "fields--error", name: "Failed save" },
    ],
    tests: ["field.test.tsx"],
    accessibility: true,
    parts: [],
    review: [],
  };
  render(
    <Coverage
      report={{
        rows: [row, { ...row, label: "dialog", review: ["Review focus"] }],
        errors: ["Broken source"],
        other: [
          {
            id: "old--dialog",
            title: "Dialogs",
            name: "Legacy",
            tags: ["deprecated"],
          },
        ],
      }}
    />,
  );
  expect(screen.getByText("Broken source")).toBeTruthy();
  expect(screen.getByText(/Legacy/)).toBeTruthy();
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "field" },
  });
  expect(screen.queryByText("dialog")).toBeNull();
  expect(
    screen.getByRole("link", { name: "Failed save" }).getAttribute("href"),
  ).toContain("/story/fields--error");
  expect(
    screen.getByRole("link", { name: "field.test.tsx" }).getAttribute("href"),
  ).toContain("/field.test.tsx");
  fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
  fireEvent.click(screen.getByRole("checkbox"));
  expect(screen.getByText("Review focus")).toBeTruthy();
  expect(screen.queryByText("field")).toBeNull();
});

test("the generated inventory loads when available and fresh checkouts explain how to generate it", async () => {
  const { existsSync } = await import("node:fs");
  const { container, unmount } = render(<Coverage />);
  if (existsSync("../../target/catalog-coverage.json")) {
    expect(container.querySelectorAll("article").length).toBeGreaterThan(0);
  } else {
    expect(container.textContent).toContain("npm run coverage");
  }
  unmount();
});
