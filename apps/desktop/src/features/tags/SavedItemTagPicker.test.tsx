// @vitest-environment jsdom

import { fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SavedItemTagPicker } from "./SavedItemTagPicker";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async () => ({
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
  }),
}));

test.each(["documents", "files"] as const)(
  "a ticket conversion leaves the tag selectable for %s",
  async (collection) => {
    const onToggle = vi.fn(async () => {});
    render(
      <TestReads>
        <SavedItemTagPicker
          collection={collection}
          names={[]}
          onToggle={onToggle}
          onGroupChange={vi.fn()}
        >
          <button type="button">Add tag</button>
        </SavedItemTagPicker>
      </TestReads>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Add tag" }));
    fireEvent.click(await screen.findByRole("option", { name: "bug" }));
    expect(onToggle).toHaveBeenCalledWith("bug", true);
  },
);
