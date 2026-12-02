// @vitest-environment jsdom
import { invoke } from "@tauri-apps/api/core";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { LibraryTagFilterMenu } from "./LibraryTagControls";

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

it.each(["documents", "files"] as const)(
  "shows pending and failed tag reads until %s gets a known empty vocabulary",
  async (collection) => {
    let rejectRead!: (error: Error) => void;
    vi.mocked(invoke)
      .mockReturnValueOnce(new Promise((_, reject) => (rejectRead = reject)))
      .mockResolvedValue({ groups: [], tags: [], read_only: false });
    const onChange = vi.fn();
    const user = userEvent.setup();
    render(
      <LibraryTagFilterMenu
        collection={collection}
        filter={{ untagged: true }}
        onChange={onChange}
        {...(collection === "files" && {
          fileTypes: {
            options: [{ value: "all", label: "All types" }],
            selected: "all",
            onSelect: vi.fn(),
            onClear: vi.fn(),
          },
        })}
      />,
      { wrapper: TestReads },
    );
    await user.click(screen.getByRole("button", { name: "Filters" }));
    const menu = within(screen.getByRole("dialog", { name: "Filters" }));
    expect(
      menu
        .getByRole("option", { name: "Untagged" })
        .getAttribute("aria-checked"),
    ).toBe("true");
    if (collection === "files")
      expect(menu.getByRole("option", { name: "File type" })).toBeTruthy();
    await user.click(menu.getByRole("option", { name: "Other tags" }));
    expect(menu.getByRole("status").textContent).toContain("Loading tags");
    expect(menu.queryByText("No tags")).toBeNull();

    await act(async () => rejectRead(new Error("read failed")));
    expect(await menu.findByText("Couldn't load workspace tags")).toBeTruthy();
    expect(menu.queryByText("No tags")).toBeNull();
    await user.click(menu.getByRole("button", { name: "Retry" }));
    expect(await menu.findByText("No tags")).toBeTruthy();
    expect(menu.queryByRole("alert")).toBeNull();
    expect(onChange).not.toHaveBeenCalled();
  },
);

it("shows and removes a name-based row filter without clearing other choices", async () => {
  vi.mocked(invoke).mockResolvedValue({
    groups: [],
    tags: [
      { id: "spec-id", name: "spec", group_id: null },
      { id: "review-id", name: "review", group_id: null },
    ],
    read_only: false,
  });
  const onChange = vi.fn();
  const user = userEvent.setup();
  render(
    <LibraryTagFilterMenu
      collection="documents"
      filter={{ tags: ["spec", "unresolved"], tag_ids: ["review-id"] }}
      onChange={onChange}
    />,
    { wrapper: TestReads },
  );
  await user.click(screen.getByRole("button", { name: "Filters" }));
  const menu = within(screen.getByRole("dialog", { name: "Filters" }));
  await user.click(menu.getByRole("option", { name: "Other tags" }));
  const named = await menu.findByRole("option", { name: "spec" });
  expect(named.getAttribute("aria-checked")).toBe("true");
  await user.click(named);
  expect(onChange).toHaveBeenLastCalledWith({
    tags: ["unresolved"],
    tag_ids: ["review-id"],
  });

  const dialog = screen.getByRole("dialog", { name: "Filters" });
  const footer = dialog.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-leading"]')
      ?.contains(menu.getByRole("button", { name: "Clear all" })),
  ).toBe(true);
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-trailing"]')
      ?.contains(menu.getByRole("button", { name: "Done" })),
  ).toBe(true);
});
