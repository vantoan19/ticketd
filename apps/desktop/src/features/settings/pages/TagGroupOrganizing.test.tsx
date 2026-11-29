// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { TagsPage } from "./TagsPage";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const type = { id: "kind", name: "Type" };
const area = { id: "area", name: "Area" };
const bug = { id: "bug", name: "bug", group_id: type.id };
const vocabulary = { groups: [type, area], tags: [bug], read_only: false };

afterEach(() => {
  cleanup();
  invoke.mockReset();
});

function renderPage() {
  render(
    <TestReads>
      <StatusLineRegion>
        <TagsPage />
      </StatusLineRegion>
    </TestReads>,
  );
}

async function chooseAction(group: string, action: string) {
  const opening = await screen.findByRole("button", {
    name: `${group} actions`,
  });
  fireEvent.keyDown(opening, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: action }));
}

test("Rename, Move down, and dragging update the saved Settings groups", async () => {
  let groups = vocabulary.groups;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({ ...vocabulary, groups });
    if (command === "rename_ticket_tag_group") {
      expect(args).toEqual({
        groupId: type.id,
        expectedName: "Type",
        name: "Category",
      });
      groups = [{ ...type, name: "Category" }, area];
      return Promise.resolve();
    }
    if (command === "move_ticket_tag_group") {
      expect(args).toEqual({
        groupId: type.id,
        targetId: area.id,
        expectedOrder: groups.map(({ id }) => id),
      });
      groups = groups.slice().reverse();
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });
  renderPage();
  await chooseAction("Type", "Rename…");
  const dialog = await screen.findByRole("dialog", { name: "Rename group" });
  fireEvent.change(within(dialog).getByLabelText("Group name"), {
    target: { value: "Category" },
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Rename group" }));
  await chooseAction("Category", "Move down");
  const groupHeadings = () =>
    screen
      .getAllByRole("heading", { level: 2 })
      .map((heading) => heading.textContent);
  await waitFor(() =>
    expect(groupHeadings()).toEqual(["Area", "Category", "Other tags"]),
  );
  const grip = (name: string) => {
    const handle = screen
      .getByRole("region", { name })
      .querySelector('[draggable="true"]');
    if (!handle)
      throw new Error(`The ${name} group drag handle is unavailable`);
    return handle;
  };
  const categoryGrip = await waitFor(() => grip("Category"));
  const areaGrip = grip("Area");
  const dragData = new Map<string, string>();
  const dataTransfer = {
    setData: (type: string, data: string) => dragData.set(type, data),
    getData: (type: string) => dragData.get(type),
    get types() {
      return Array.from(dragData.keys());
    },
    effectAllowed: "",
    dropEffect: "",
  };
  fireEvent.dragStart(categoryGrip, { dataTransfer });
  fireEvent.dragOver(areaGrip, { dataTransfer });
  fireEvent.drop(areaGrip, { dataTransfer });
  await waitFor(() =>
    expect(groupHeadings()).toEqual(["Category", "Area", "Other tags"]),
  );
  expect(
    invoke.mock.calls.filter(([name]) => name === "move_ticket_tag_group"),
  ).toHaveLength(2);
});

test("Removing a group moves its tags to Other and Undo explains the conflicting ticket", async () => {
  let removed = false;
  let readFailed = false;
  invoke.mockImplementation((command) => {
    if (command === "ticket_tag_vocabulary") {
      if (!removed) return Promise.resolve(vocabulary);
      if (!readFailed) {
        readFailed = true;
        return Promise.reject(new Error("Could not refresh workspace tags"));
      }
      return Promise.resolve({
        ...vocabulary,
        groups: [area],
        tags: [{ ...bug, group_id: null }],
      });
    }
    if (command === "remove_ticket_tag_group") {
      removed = true;
      return Promise.resolve({
        group: type,
        removal_id: "020a4358-5dfb-4283-a2b6-a55d38978605",
        previous_order: [type.id, area.id],
        tags: [{ id: bug.id, name: bug.name }],
      });
    }
    if (command === "undo_ticket_tag_group_removal") {
      return Promise.reject({
        code: "conflict",
        message:
          "T-KQ4 now has more than one of the group's tags; review its assignments before restoring the group",
      });
    }
    throw new Error(`Unexpected command ${command}`);
  });
  renderPage();
  await chooseAction("Type", "Remove group");
  const other = await screen.findByRole("region", { name: "Other tags" });
  expect(within(other).getByText("bug")).toBeTruthy();
  expect(screen.queryByRole("region", { name: "Type" })).toBeNull();
  expect(
    await screen.findByText("Removed Type. Its tags stay on their tickets"),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(
    await screen.findByText(
      /Couldn't restore Type\. T-KQ4 now has more than one of the group's tags/,
    ),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await waitFor(() =>
    expect(screen.queryByText("Couldn't load tags")).toBeNull(),
  );
  expect(
    within(screen.getByRole("region", { name: "Other tags" })).getByText("bug"),
  ).toBeTruthy();
});
