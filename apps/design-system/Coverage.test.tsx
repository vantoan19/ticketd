import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, test, expect } from "vitest";
import { Coverage } from "./Coverage";

afterEach(cleanup);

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
        stories: [
          {
            id: "fields--default",
            name: "Entry",
            title: "Fields",
            source: "field.stories.tsx",
            tags: ["canonical", "manifest"],
            approved: true,
          },
          {
            id: "fields--error",
            name: "Failed save",
            title: "Fields",
            source: "field.stories.tsx",
            tags: [],
            approved: false,
          },
        ],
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
  expect(
    screen.getByRole("region", { name: "Catalog checks" }).textContent,
  ).toContain("1 of 2 stories approved as references");
  expect(screen.getByText("Broken source")).toBeTruthy();
  expect(screen.getByText(/Legacy/)).toBeTruthy();
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "field" },
  });
  expect(screen.queryByText("Dialog")).toBeNull();
  expect(
    screen.getByRole("link", { name: "Failed save" }).getAttribute("href"),
  ).toContain("/story/fields--error");
  expect(
    screen.getByRole("link", { name: "field.test.tsx" }).getAttribute("href"),
  ).toContain("/field.test.tsx");
  fireEvent.keyDown(screen.getByRole("searchbox"), { key: "Escape" });
  fireEvent.click(screen.getByRole("checkbox"));
  expect(screen.getByText("Review focus")).toBeTruthy();
  expect(screen.queryByText("Field")).toBeNull();
});

test("the generated inventory loads when available and fresh checkouts explain how to generate it", async () => {
  const { existsSync } = await import("node:fs");
  const { container } = render(<Coverage />);
  if (existsSync("../../target/catalog-coverage.json")) {
    expect(container.querySelectorAll("article").length).toBeGreaterThan(0);
  } else {
    expect(container.textContent).toContain("npm run coverage");
  }
});

test("Coverage finds the Ticket picker by component name or readable label", () => {
  const row = {
    section: "Product Components",
    label: "ticket-picker",
    id: "tickets--pick",
    docs: null,
    source: null,
    states: [],
    parts: [],
    tests: [],
    review: [],
    accessibility: true,
  };
  const { getByRole, getByText, queryByText } = render(
    <Coverage
      report={{
        rows: [row, { ...row, label: "tag-picker" }],
        stories: [],
        errors: [],
        other: [],
      }}
    />,
  );
  for (const value of [
    "TicketPicker",
    "ticketPicker",
    "ticket picker",
    "ticket-picker",
    "ticketpicker",
  ]) {
    fireEvent.change(getByRole("searchbox"), { target: { value } });
    expect(getByRole("status").textContent).toContain("1 of 2");
    expect(getByText("Ticket picker")).toBeTruthy();
    expect(queryByText("Tag picker")).toBeNull();
  }
});
