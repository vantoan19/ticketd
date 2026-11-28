// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { TagsPage } from "./TagsPage";
import { TestReads } from "@/lib/workspace-reads/testing";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const empty = { groups: [], tags: [], read_only: false };

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

test("Tags offers Retry before the first successful read and explains read-only access", async () => {
  invoke
    .mockRejectedValueOnce(new Error("Read failed"))
    .mockResolvedValue({ ...empty, read_only: true });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );

  expect((await screen.findByRole("alert")).textContent).toContain(
    "Couldn't load workspace tags",
  );
  expect(screen.queryByText("No tag groups yet")).toBeNull();
  expect(
    screen.getByRole("button", { name: "New group" }).hasAttribute("disabled"),
  ).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  expect(await screen.findByText("No tag groups yet")).toBeTruthy();
  expect(screen.getByText("This workspace is read-only.")).toBeTruthy();
  expect(
    screen.getByRole("button", { name: "New group" }).hasAttribute("disabled"),
  ).toBe(true);
});

test("Tags creates a group and reads its saved tags back", async () => {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  Element.prototype.scrollIntoView = () => {};
  const group = { id: "group-1", name: "Type" };
  invoke.mockImplementation((command) => {
    if (command === "ticket_tag_vocabulary") return Promise.resolve(empty);
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  await screen.findByText("No tag groups yet");
  fireEvent.click(screen.getByRole("button", { name: "New group" }));
  const dialog = await screen.findByRole("dialog", { name: "New group" });
  fireEvent.change(within(dialog).getByLabelText("Group name"), {
    target: { value: "Type" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: /New tags/ }));
  const search = await screen.findByLabelText("Search tags");
  fireEvent.change(search, { target: { value: "bug" } });
  fireEvent.click(await screen.findByRole("option", { name: "Create “bug”" }));
  fireEvent.keyDown(search, { key: "Escape" });
  invoke.mockImplementation((command) => {
    if (command === "create_ticket_tag_group") return Promise.resolve(group);
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [group],
        tags: [{ id: "tag-1", name: "bug", group_id: group.id }],
      });
    throw new Error(`Unexpected command ${command}`);
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Create group" }));
  const section = await screen.findByRole("region", { name: "Type" });
  expect(invoke).toHaveBeenCalledWith("create_ticket_tag_group", {
    name: "Type",
    tags: ["bug"],
  });
  expect(within(section).getByText("bug")).toBeTruthy();
});

test("a tag opens its Appearance page and Escape restores focus to the row", async () => {
  const tag = {
    id: "tag-1",
    name: "bug",
    group_id: "group-1",
    color: "neutral",
    description: "Worked before",
    usage_count: 2,
  };
  invoke.mockImplementation((command, input) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...empty,
        groups: [{ id: "group-1", name: "Type", look: "tint" }],
        tags: [tag],
      });
    if (command === "update_ticket_tag_color") {
      tag.color = input.color;
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });
  render(
    <TestReads>
      <TagsPage />
    </TestReads>,
  );
  const row = await screen.findByRole("button", { name: "Open bug" });
  expect(screen.getByText("2 tickets")).toBeTruthy();
  row.focus();
  fireEvent.click(row);
  expect(screen.getByRole("heading", { name: "bug" })).toBeTruthy();
  expect(screen.getByRole("textbox", { name: "Description" })).toHaveProperty(
    "value",
    "Worked before",
  );
  fireEvent.click(screen.getByRole("radio", { name: "Red" }));
  expect(await screen.findByText("Red")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("update_ticket_tag_color", {
    id: "tag-1",
    color: "red",
  });
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.getByRole("button", { name: "Open bug" })).toBe(
    document.activeElement,
  );
});
