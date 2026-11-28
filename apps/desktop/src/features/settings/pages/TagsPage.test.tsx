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
