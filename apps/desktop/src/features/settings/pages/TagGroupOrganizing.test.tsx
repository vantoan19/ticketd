// @vitest-environment jsdom
import {
  act,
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
import {
  clearWorkspaceFailure,
  reportWorkspaceFailure,
} from "@/lib/workspace-state";
import { TagsPage } from "./TagsPage";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const type = { id: "kind", name: "Type" };
const area = { id: "area", name: "Area" };
const bug = { id: "bug", name: "bug", group_id: type.id };
const vocabulary = { groups: [type, area], tags: [bug], read_only: false };

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  clearWorkspaceFailure();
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
    await screen.findByText(
      "Removed Type. Its tags stay assigned to their items",
    ),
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

test("Edit scope refreshes stale overlaps, requires new choices, and offers Undo", async () => {
  const design = { id: "design", name: "design", group_id: type.id };
  const document = {
    reference: "document:sample",
    collection: "documents",
    title: "Review notes",
    trashed: false,
    candidates: [bug, design],
  };
  const preview = {
    basis: "before-change",
    destination_name: "Type",
    affected_tickets: 0,
    affected_documents: 1,
    conflicts: [document],
  };
  let scoped = false;
  let stale = false;
  let moveRequestId = "";
  let finishUndo!: () => void;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({
        ...vocabulary,
        groups: [
          { ...type, scope: scoped ? ["tickets", "documents"] : ["tickets"] },
          area,
        ],
        tags: [
          {
            ...bug,
            usage_count: 1,
            document_usage_count: scoped ? 0 : 1,
            file_usage_count: 2,
          },
          { ...design, document_usage_count: 1 },
        ],
      });
    if (command === "preview_ticket_tag_move") {
      if (args.change.destination.id === area.id)
        return Promise.resolve({
          basis: "area",
          scope_before: ["tickets"],
          destination_name: "Area",
          affected_tickets: 0,
          conflicts: [],
        });
      expect(args.change).toEqual({
        destination: {
          kind: "scope",
          id: type.id,
          scope: ["tickets", "documents"],
        },
        tags: [],
      });
      return Promise.resolve({
        ...preview,
        basis: stale ? "refreshed" : preview.basis,
      });
    }
    if (command === "apply_ticket_tag_move") {
      expect(args.choices).toEqual([
        { reference: "document:sample", tag_id: "design" },
      ]);
      if (!stale) {
        stale = true;
        return Promise.reject({
          code: "review_changed",
          message: "Preview changed",
        });
      }
      expect(args.basis).toBe("refreshed");
      moveRequestId = args.requestId;
      scoped = true;
      return Promise.resolve({
        ...preview,
        changed_tickets: 0,
        changed_documents: 1,
      });
    }
    if (command === "undo_ticket_tag_move") {
      expect(args.moveRequestId).toBe(moveRequestId);
      return new Promise<void>((resolve) => {
        finishUndo = () => {
          scoped = false;
          resolve();
        };
      });
    }
    throw new Error(`Unexpected command ${command}`);
  });
  renderPage();
  expect(await screen.findByText("Files 2")).toBeTruthy();
  await chooseAction("Type", "Edit scope…");
  const dialog = await screen.findByRole("dialog", {
    name: "Edit scope for Type",
  });
  fireEvent.click(within(dialog).getByRole("checkbox", { name: "Documents" }));
  expect(await within(dialog).findByText("Review notes")).toBeTruthy();
  const apply = within(dialog).getByRole("button", { name: "Apply scope" });
  expect(apply.hasAttribute("disabled")).toBe(true);
  fireEvent.click(within(dialog).getByRole("radio", { name: "design" }));
  fireEvent.click(apply);
  await within(dialog).findByText(/Assignments changed during review/);
  expect(apply.hasAttribute("disabled")).toBe(true);
  fireEvent.click(within(dialog).getByRole("radio", { name: "design" }));
  fireEvent.click(apply);
  expect(await screen.findByText("Updated scope for Type")).toBeTruthy();
  expect(
    await screen.findByLabelText("Applies to Tickets, Documents"),
  ).toBeTruthy();
  fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
  await chooseAction("Area", "Edit scope…");
  const next = await screen.findByRole("dialog", {
    name: "Edit scope for Area",
  });
  const files = within(next).getByRole<HTMLInputElement>("checkbox", {
    name: "Files",
  });
  fireEvent.click(files);
  expect(files.checked).toBe(true);
  await act(async () => finishUndo());
  expect(screen.getByRole("dialog", { name: "Edit scope for Area" })).toBe(
    next,
  );
  expect(files.checked).toBe(true);

  fireEvent.click(within(next).getByRole("button", { name: "Cancel" }));
  const typeGroup = await screen.findByRole("region", { name: "Type" });
  expect(within(typeGroup).getByLabelText("Applies to Tickets")).toBeTruthy();
});

test.each(["remain changed", "return to the reviewed state"])(
  "a scope preview can proceed when assignments %s after unlock",
  async (assignmentState) => {
    const reuseAttempt = assignmentState === "return to the reviewed state";
    const design = { id: "design", name: "design", group_id: type.id };
    const first = {
      reference: "document:first",
      collection: "documents",
      title: "First Document",
      trashed: false,
      candidates: [bug, design],
    };
    const second = {
      ...first,
      reference: "document:second",
      title: "Second Document",
    };
    let changed = false;
    let rejectedRequestId = "";
    invoke.mockImplementation((command, args) => {
      if (command === "ticket_tag_vocabulary")
        return Promise.resolve({ ...vocabulary, tags: [bug, design] });
      if (command === "preview_ticket_tag_move")
        return Promise.resolve({
          basis: changed ? "second" : "first",
          destination_name: "Type",
          affected_tickets: 0,
          affected_documents: changed ? 2 : 1,
          conflicts: changed ? [first, second] : [first],
        });
      if (command === "apply_ticket_tag_move") {
        if (!rejectedRequestId) {
          changed = true;
          rejectedRequestId = args.requestId;
          return Promise.reject({
            code: "workspace_locked",
            message: "locked",
          });
        }
        if (reuseAttempt) {
          expect(args.requestId).toBe(rejectedRequestId);
          expect(args.basis).toBe("first");
          expect(args.choices).toEqual([
            { reference: first.reference, tag_id: design.id },
          ]);
        } else {
          expect(args.requestId).not.toBe(rejectedRequestId);
          expect(args.basis).toBe("second");
          expect(args.choices).toEqual([
            { reference: first.reference, tag_id: bug.id },
            { reference: second.reference, tag_id: design.id },
          ]);
        }
        return Promise.resolve({
          destination_name: "Type",
          affected_tickets: 0,
          changed_tickets: 0,
          changed_documents: 2,
        });
      }
      throw new Error(`Unexpected command ${command}`);
    });

    renderPage();
    await chooseAction("Type", "Edit scope…");
    const dialog = within(
      await screen.findByRole("dialog", { name: "Edit scope for Type" }),
    );
    fireEvent.click(dialog.getByRole("checkbox", { name: "Documents" }));
    const firstChoices = within(
      await dialog.findByRole("radiogroup", { name: first.title }),
    );
    fireEvent.click(firstChoices.getByRole("radio", { name: "design" }));
    fireEvent.click(dialog.getByRole("button", { name: "Apply scope" }));
    await dialog.findByText(/Another ticketd operation is using the workspace/);
    act(() => clearWorkspaceFailure());

    const secondChoices = within(
      await dialog.findByRole("radiogroup", { name: second.title }),
    );
    expect(firstChoices.queryByRole("radio", { checked: true })).toBeNull();
    expect(
      secondChoices
        .getByRole("radio", { name: "design" })
        .hasAttribute("disabled"),
    ).toBe(false);
    fireEvent.click(firstChoices.getByRole("radio", { name: "bug" }));
    fireEvent.click(secondChoices.getByRole("radio", { name: "design" }));
    if (reuseAttempt) {
      changed = false;
      act(() => reportWorkspaceFailure("workspace_locked", "locked again"));
      act(() => clearWorkspaceFailure());
      await waitFor(() => expect(dialog.queryByText(second.title)).toBeNull());
      expect(
        firstChoices.getByRole("radio", { name: "design", checked: true }),
      ).toBeTruthy();
      fireEvent.click(dialog.getByRole("button", { name: "Retry apply" }));
    } else {
      fireEvent.click(dialog.getByRole("button", { name: "Apply scope" }));
    }
    expect(await screen.findByText("Updated scope for Type")).toBeTruthy();
  },
);

test("a scope write with a lost reply can recover its Undo after a newer preview", async () => {
  const design = { id: "design", name: "design", group_id: type.id };
  const conflict = {
    reference: "document:sample",
    collection: "documents",
    title: "Review notes",
    trashed: false,
    candidates: [bug, design],
  };
  let committed = false;
  let submission: unknown;
  invoke.mockImplementation((command, args) => {
    if (command === "ticket_tag_vocabulary")
      return Promise.resolve({ ...vocabulary, tags: [bug, design] });
    if (command === "preview_ticket_tag_move")
      return Promise.resolve({
        basis: committed ? "after-commit" : "before-commit",
        scope_before: committed ? ["tickets", "documents"] : ["tickets"],
        destination_name: "Type",
        affected_tickets: 0,
        affected_documents: committed ? 0 : 1,
        conflicts: committed ? [] : [conflict],
      });
    if (command === "apply_ticket_tag_move") {
      if (!committed) {
        committed = true;
        submission = args;
        return Promise.reject(new Error("Lost reply"));
      }
      expect(args).toEqual(submission);
      return Promise.resolve({
        destination_name: "Type",
        affected_tickets: 0,
        changed_tickets: 0,
        changed_documents: 1,
      });
    }
    if (command === "undo_ticket_tag_move") {
      expect(args.moveRequestId).toBe(
        (submission as { requestId: string }).requestId,
      );
      return Promise.resolve();
    }
    throw new Error(`Unexpected command ${command}`);
  });

  renderPage();
  await chooseAction("Type", "Edit scope…");
  const dialog = within(
    await screen.findByRole("dialog", { name: "Edit scope for Type" }),
  );
  fireEvent.click(dialog.getByRole("checkbox", { name: "Documents" }));
  fireEvent.click(await dialog.findByRole("radio", { name: "design" }));
  fireEvent.click(dialog.getByRole("button", { name: "Apply scope" }));
  await dialog.findByText(/Lost reply/);
  act(() => reportWorkspaceFailure("workspace_locked", "locked"));
  act(() => clearWorkspaceFailure());
  await waitFor(() => expect(dialog.queryByText(conflict.title)).toBeNull());

  const retry = dialog.getByRole("button", { name: "Retry apply" });
  expect(retry.hasAttribute("disabled")).toBe(false);
  fireEvent.click(retry);
  expect(await screen.findByText("Updated scope for Type")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(await screen.findByText("Restored scope for Type")).toBeTruthy();
});

test.each(["preview", "apply"])(
  "a tag group removed during scope %s offers Close and refreshes the list",
  async (missingDuring) => {
    let removed = false;
    invoke.mockImplementation((command) => {
      if (command === "ticket_tag_vocabulary")
        return Promise.resolve(
          removed ? { ...vocabulary, groups: [area], tags: [] } : vocabulary,
        );
      if (command === "preview_ticket_tag_move") {
        if (missingDuring === "preview") removed = true;
        return removed
          ? Promise.reject({ code: "not_found", message: "Group was removed" })
          : Promise.resolve({
              basis: "before-removal",
              destination_name: "Type",
              scope_before: ["tickets"],
              affected_tickets: 0,
              conflicts: [],
            });
      }
      if (command === "apply_ticket_tag_move") {
        removed = true;
        return Promise.reject({
          code: "not_found",
          message: "Group was removed",
        });
      }
      throw new Error(`Unexpected command ${command}`);
    });

    renderPage();
    await chooseAction("Type", "Edit scope…");
    const dialog = within(
      await screen.findByRole("dialog", { name: "Edit scope for Type" }),
    );
    fireEvent.click(dialog.getByRole("checkbox", { name: "Documents" }));
    if (missingDuring === "apply") {
      await dialog.findByText(/Existing values in.*Documents/);
      fireEvent.click(dialog.getByRole("button", { name: "Apply scope" }));
    }
    const close = await dialog.findByRole("button", { name: "Close" });
    expect(dialog.queryByRole("button", { name: "Retry apply" })).toBeNull();
    expect(
      dialog
        .getByRole("button", { name: "Apply scope" })
        .hasAttribute("disabled"),
    ).toBe(true);
    fireEvent.click(close);
    expect(await screen.findByRole("region", { name: "Area" })).toBeTruthy();
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Type" })).toBeNull(),
    );
    expect(
      invoke.mock.calls.filter(
        ([command]) => command === "apply_ticket_tag_move",
      ),
    ).toHaveLength(missingDuring === "apply" ? 1 : 0);
  },
);
