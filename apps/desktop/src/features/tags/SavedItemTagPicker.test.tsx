// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { Button } from "@/components/ui/button";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SavedItemTagPicker } from "./SavedItemTagPicker";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  vi.resetAllMocks();
});

it("requires a fresh group selection after a conflict and guards Undo", async () => {
  vi.mocked(invoke).mockResolvedValue({
    groups: [{ id: "phase", name: "Phase", scope: ["files"] }],
    tags: [
      { id: "idea", name: "idea", group_id: "phase" },
      { id: "started", name: "started", group_id: "phase" },
      { id: "done", name: "done", group_id: "phase" },
    ],
    read_only: false,
  });
  let saved: string | null = "started";
  const change = vi.fn(
    async (_id: string, expected: string | null, next: string | null) => {
      if (saved !== expected)
        throw { code: "conflict", message: "The group value changed" };
      saved = next;
    },
  );
  function Picker() {
    const [names, setNames] = useState(["idea"]);
    return (
      <StatusLineRegion>
        <SavedItemTagPicker
          collection="files"
          names={names}
          onToggle={vi.fn()}
          onGroupChange={async (...args) => {
            try {
              await change(...args);
            } finally {
              setNames(saved === null ? [] : [saved]);
            }
          }}
        >
          <Button>Edit tags</Button>
        </SavedItemTagPicker>
      </StatusLineRegion>
    );
  }

  const user = userEvent.setup();
  render(<Picker />, { wrapper: TestReads });
  await user.click(screen.getByRole("button", { name: "Edit tags" }));
  const picker = within(screen.getByRole("dialog", { name: "Edit tags" }));
  await user.click(await picker.findByRole("option", { name: "done" }));
  expect(
    await picker.findByText(/review the checked value and choose again/i),
  ).toBeTruthy();
  expect(picker.queryByRole("button", { name: "Retry" })).toBeNull();
  expect(
    picker
      .getByRole("option", { name: "started" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(change.mock.calls).toEqual([["phase", "idea", "done"]]);

  await user.click(picker.getByRole("option", { name: "done" }));
  expect(change).toHaveBeenLastCalledWith("phase", "started", "done");
  await user.keyboard("{Escape}");
  const undo = await screen.findByRole("button", { name: "Undo" });
  saved = "idea";
  await user.click(undo);
  expect(change).toHaveBeenLastCalledWith("phase", "done", "started");
  expect(await screen.findByText(/couldn't undo/i)).toBeTruthy();
  expect(saved).toBe("idea");
});

it("disables tag choices and creation until the save finishes refreshing", async () => {
  vi.mocked(invoke).mockResolvedValue({
    groups: [{ id: "phase", name: "Phase", scope: ["documents"] }],
    tags: [{ id: "idea", name: "idea", group_id: "phase" }],
    read_only: false,
  });
  let finishRefresh!: () => void;
  const refresh = new Promise<void>((resolve) => {
    finishRefresh = resolve;
  });
  const change = vi.fn();
  function Picker() {
    const [names, setNames] = useState<string[]>([]);
    return (
      <SavedItemTagPicker
        collection="documents"
        names={names}
        onToggle={vi.fn()}
        onGroupChange={async (group, previous, next) => {
          change(group, previous, next);
          // The coordinated write fills the read before its refresh settles.
          setNames(next === null ? [] : [next]);
          await refresh;
        }}
      >
        <Button>Edit tags</Button>
      </SavedItemTagPicker>
    );
  }

  const user = userEvent.setup();
  render(<Picker />, { wrapper: TestReads });
  await user.click(screen.getByRole("button", { name: "Edit tags" }));
  const picker = within(screen.getByRole("dialog", { name: "Edit tags" }));
  const idea = await picker.findByRole("option", { name: "idea" });
  await user.click(idea);
  expect(idea.getAttribute("aria-checked")).toBe("true");
  expect(picker.getByRole("status").textContent).toBe("Saving tags…");

  const clear = picker.getByRole("option", { name: "No phase" });
  expect(clear.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(clear);
  const search = picker.getByRole("combobox");
  await user.type(search, "new");
  expect(picker.queryByRole("option", { name: "Create “new”" })).toBeNull();
  expect(change).toHaveBeenCalledExactlyOnceWith("phase", null, "idea");

  await act(async () => finishRefresh());
  expect(picker.queryByRole("status")).toBeNull();
  expect(picker.getByRole("option", { name: "Create “new”" })).toBeTruthy();
  expect(change).toHaveBeenCalledTimes(1);
  await user.clear(search);
  const enabledClear = picker.getByRole("option", { name: "No phase" });
  expect(enabledClear.getAttribute("aria-disabled")).toBe("false");
  await user.click(enabledClear);
  expect(change).toHaveBeenLastCalledWith("phase", "idea", null);
});

const vocabulary = (filesScoped: boolean) => ({
  groups: [
    {
      id: "phase",
      name: "Phase",
      scope: filesScoped ? ["tickets", "files"] : ["tickets"],
    },
  ],
  tags: [
    { id: "started", name: "started", group_id: "phase" },
    { id: "done", name: "done", group_id: "phase" },
  ],
  read_only: false,
});

async function openPicker(
  onToggle: (name: string, present: boolean) => Promise<void>,
  onGroupChange = vi.fn().mockResolvedValue(undefined),
) {
  const user = userEvent.setup();
  render(
    <TestReads>
      <StatusLineRegion>
        <SavedItemTagPicker
          collection="files"
          names={["started"]}
          onToggle={onToggle}
          onGroupChange={onGroupChange}
        >
          <Button>Edit tags</Button>
        </SavedItemTagPicker>
      </StatusLineRegion>
    </TestReads>,
  );
  await user.click(screen.getByRole("button", { name: "Edit tags" }));
  return {
    user,
    picker: within(screen.getByRole("dialog", { name: "Edit tags" })),
    onGroupChange,
  };
}

it("a newly scoped tag requires another choice with the refreshed group value", async () => {
  let filesScoped = false;
  vi.mocked(invoke).mockImplementation(async () => vocabulary(filesScoped));
  const onToggle = vi.fn(async () => {
    filesScoped = true;
    throw { code: "conflict", message: "The tag became a group value" };
  });
  const { user, picker, onGroupChange } = await openPicker(onToggle);
  await user.click(await picker.findByRole("option", { name: "done" }));
  expect(onToggle).toHaveBeenCalledWith("done", true);
  expect(onGroupChange).not.toHaveBeenCalled();
  expect(await picker.findByText(/Review the checked value/)).toBeTruthy();
  expect(
    picker
      .getByRole("option", { name: "started" })
      .getAttribute("aria-checked"),
  ).toBe("true");
  expect(picker.queryByRole("button", { name: "Retry" })).toBeNull();

  await user.click(picker.getByRole("option", { name: "done" }));
  expect(onGroupChange).toHaveBeenCalledWith("phase", "started", "done");
  expect(onToggle).toHaveBeenCalledTimes(1);
});

it("a group clear choice stays searchable alongside creating a tag with that name", async () => {
  vi.mocked(invoke).mockResolvedValue(vocabulary(true));
  const onToggle = vi.fn().mockResolvedValue(undefined);
  const { user, picker, onGroupChange } = await openPicker(onToggle);
  await picker.findByRole("option", { name: "No phase" });
  await user.type(picker.getByRole("combobox"), "no phase");
  expect(picker.getByRole("option", { name: "No phase" })).toBeTruthy();
  await user.click(picker.getByRole("option", { name: "Create “no phase”" }));
  expect(onToggle).toHaveBeenCalledWith("no phase", true);
  expect(onGroupChange).not.toHaveBeenCalled();
});

it.each(["documents", "files"] as const)(
  "a ticket conversion leaves the tag selectable for %s",
  async (collection) => {
    vi.mocked(invoke).mockResolvedValue({
      groups: [{ id: "legacy-group", name: "Type", scope: ["tickets"] }],
      tags: [
        {
          id: "bug-tag",
          name: "bug",
          group_id: "legacy-group",
          converted_to_type: true,
        },
      ],
      read_only: false,
    });
    const onToggle = vi.fn().mockResolvedValue(undefined);
    render(
      <SavedItemTagPicker
        collection={collection}
        names={[]}
        onToggle={onToggle}
        onGroupChange={vi.fn()}
      >
        <Button>Add tag</Button>
      </SavedItemTagPicker>,
      { wrapper: TestReads },
    );
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Add tag" }));
    await user.click(await screen.findByRole("option", { name: "bug" }));
    expect(onToggle).toHaveBeenCalledWith("bug", true);
  },
);
