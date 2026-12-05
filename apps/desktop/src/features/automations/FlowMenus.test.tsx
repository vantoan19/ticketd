// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { IfFields } from "@/features/automations/IfFields";
import { ChangeTicketFields } from "@/features/automations/TicketStepFields";
import {
  ConditionRows,
  TriggerFields,
} from "@/features/automations/TriggerPanel";
import type { Project } from "@/lib/api/client";

vi.mock("@/features/settings/sources/use-sources", () => ({
  useSources: () => ({ entries: [] }),
}));

window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(cleanup);

const projects: Project[] = [
  {
    id: "p1",
    name: "Core",
    description: "",
    archived: false,
    paths: [],
  } as unknown as Project,
];

test("TriggerFields puts Any status last after a hairline and gives every status a leading icon", async () => {
  const onChange = vi.fn();
  render(
    <TriggerFields
      trigger={{ kind: "status_changed", to: "In review", from: null }}
      onChange={onChange}
    />,
  );

  fireEvent.keyDown(screen.getByRole("button", { name: "From: Any status" }), {
    key: "Enter",
  });
  await act(async () => {});

  const menu = screen.getByRole("menu", { name: /^From/ });
  const items = within(menu).getAllByRole("menuitemradio");
  expect(items.at(-1)?.textContent).toBe("Any status");
  expect(within(menu).getAllByRole("separator")).toHaveLength(1);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
});

test("ConditionRows Add condition menu gives every option a leading icon", async () => {
  render(
    <ConditionRows conditions={[]} projects={projects} onChange={vi.fn()} />,
  );

  fireEvent.keyDown(screen.getByRole("button", { name: "Add condition" }), {
    key: "Enter",
  });
  await act(async () => {});

  const menu = screen.getByRole("menu", { name: "Add condition" });
  const items = within(menu).getAllByRole("menuitem");
  expect(items).toHaveLength(3);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
});

test("IfFields Add check and Project menus give every row a leading icon with No project last after a hairline", async () => {
  render(
    <IfFields
      checks={[{ kind: "project", is: true }]}
      projects={projects}
      onChange={vi.fn()}
    />,
  );

  fireEvent.keyDown(screen.getByRole("button", { name: "Add check" }), {
    key: "Enter",
  });
  await act(async () => {});
  const addMenu = screen.getByRole("menu", { name: "Add check" });
  for (const item of within(addMenu).getAllByRole("menuitem")) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
  fireEvent.keyDown(addMenu, { key: "Escape" });
  await act(async () => {});

  fireEvent.keyDown(
    screen.getByRole("button", { name: "Project is: Choose a project" }),
    { key: "Enter" },
  );
  await act(async () => {});
  const projectMenu = screen.getByRole("menu", { name: /^Project is/ });
  const projectItems = within(projectMenu).getAllByRole("menuitem");
  expect(projectItems.map((item) => item.textContent)).toEqual([
    "Core",
    "No project",
  ]);
  expect(within(projectMenu).getAllByRole("separator")).toHaveLength(1);
  for (const item of projectItems) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
});

test("ChangeTicketFields Insert field menu gives every field a leading icon", async () => {
  render(
    <ChangeTicketFields
      change={{ action: "post_update", text: "" }}
      automationName="Triage"
      onChange={vi.fn()}
    />,
  );

  fireEvent.keyDown(screen.getByRole("button", { name: "Insert field" }), {
    key: "Enter",
  });
  await act(async () => {});

  const menu = screen.getByRole("menu", { name: "Insert field" });
  const items = within(menu).getAllByRole("menuitem");
  expect(items.length).toBeGreaterThan(0);
  for (const item of items) {
    expect(item.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  }
});
