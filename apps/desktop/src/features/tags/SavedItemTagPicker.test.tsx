// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { cleanup, render, screen, within } from "@testing-library/react";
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
