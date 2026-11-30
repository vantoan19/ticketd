// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { TicketTag } from "@/lib/api/ticket-tag-groups";
import { TagIconPicker } from "./TagIconPicker";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView = () => {};

const columns = 9;
const cell = 34; // 32px and a 2px gap

// jsdom has no layout: draw each category as rows of nine under its own heading.
beforeEach(() => {
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(
    function (this: Element) {
      const group = this.closest("[cmdk-group]");
      if (!group || !this.hasAttribute("cmdk-item"))
        return new DOMRect(0, 0, 0, 0);
      const groups = [...document.querySelectorAll("[cmdk-group]")];
      const items = [...group.querySelectorAll("[cmdk-item]")];
      const index = items.indexOf(this);
      return new DOMRect(
        (index % columns) * cell,
        groups.indexOf(group) * 1000 + Math.floor(index / columns) * cell,
        32,
        32,
      );
    },
  );
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const tag = (icon: TicketTag["icon"]): TicketTag =>
  ({ id: "tag-1", name: "bug", color: "red", icon }) as TicketTag;

function setup(icon: TicketTag["icon"] = null) {
  const onPick = vi.fn();
  const onUpload = vi.fn();
  render(
    <TagIconPicker
      tag={tag(icon)}
      disabled={false}
      busy={false}
      onPick={onPick}
      onUpload={onUpload}
    />,
  );
  return { onPick, onUpload };
}

const opened = async (icon?: TicketTag["icon"]) => {
  const handlers = setup(icon);
  fireEvent.click(screen.getByRole("button", { name: /^Icon: / }));
  return { ...handlers, search: await screen.findByLabelText("Search icons") };
};

const highlighted = () =>
  screen
    .getAllByRole("option")
    .filter((option) => option.getAttribute("aria-selected") === "true")
    .map((option) => option.getAttribute("aria-label"));

test("the Icon button names the current icon in every state", () => {
  const { unmount } = render(
    <TagIconPicker
      tag={tag(null)}
      disabled={false}
      busy={false}
      onPick={vi.fn()}
      onUpload={vi.fn()}
    />,
  );
  expect(screen.getByRole("button", { name: "Icon: No icon" })).toBeTruthy();
  unmount();
  for (const [icon, name] of [
    [{ kind: "builtin", glyph: "bug" }, "Icon: Beetle"],
    [{ kind: "image", png: "AAAA" }, "Icon: Uploaded image"],
    // A glyph name from a newer ticketd reads in words.
    [{ kind: "builtin", glyph: "satellite_dish" }, "Icon: Satellite dish"],
  ] as const) {
    const view = render(
      <TagIconPicker
        tag={tag(icon)}
        disabled={false}
        busy={false}
        onPick={vi.fn()}
        onUpload={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name })).toBeTruthy();
    view.unmount();
  }
});

test("search finds a glyph by keyword, highlights the first match and Enter picks it", async () => {
  const { onPick, search } = await opened();
  expect(screen.getAllByRole("option")).toHaveLength(96);
  fireEvent.change(search, { target: { value: "PRIORITY" } });
  expect(
    screen
      .getAllByRole("option")
      .map((option) => option.getAttribute("aria-label")),
  ).toEqual(["Flag", "Chevrons up", "Equals sign", "Chevrons down"]);
  expect(highlighted()).toEqual(["Flag"]);
  fireEvent.keyDown(search, { key: "Enter" });
  expect(onPick).toHaveBeenCalledExactlyOnceWith("flag");
  expect(screen.queryByLabelText("Search icons")).toBeNull();
});

test("a search with no match says so and keeps Upload image in the footer", async () => {
  const { search } = await opened();
  fireEvent.change(search, { target: { value: "zebra" } });
  expect(screen.getByText("No icons match “zebra”")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Upload image…" })).toBeTruthy();
});

test("the picker opens on the current glyph, or on nothing without one", async () => {
  await opened({ kind: "builtin", glyph: "wrench" });
  expect(highlighted()).toEqual(["Wrench"]);
});

test("with no glyph nothing is highlighted and Enter does nothing", async () => {
  const { onPick, search } = await opened(null);
  expect(highlighted()).toEqual([]);
  fireEvent.keyDown(search, { key: "Enter" });
  expect(onPick).not.toHaveBeenCalled();
});

test("arrows move through the grid as drawn and Home and End jump to the ends", async () => {
  const { onPick, search } = await opened({ kind: "builtin", glyph: "bug" });
  const press = (key: string) => fireEvent.keyDown(search, { key });
  press("ArrowRight");
  expect(highlighted()).toEqual(["Sparkles"]);
  press("ArrowLeft");
  expect(highlighted()).toEqual(["Beetle"]);
  press("ArrowDown");
  expect(highlighted()).toEqual(["Open book"]); // the glyph below, not the next one
  press("ArrowDown");
  expect(highlighted()).toEqual(["Flag"]); // across the heading
  press("ArrowUp");
  expect(highlighted()).toEqual(["Open book"]);
  press("End");
  expect(highlighted()).toEqual(["Gift"]);
  press("Home");
  expect(highlighted()).toEqual(["Beetle"]);
  expect(onPick).not.toHaveBeenCalled(); // arrows only move the highlight
});

test("Escape closes only the picker and returns focus to the Icon button", async () => {
  const { search } = await opened();
  const onKeyDown = vi.fn();
  window.addEventListener("keydown", onKeyDown);
  fireEvent.keyDown(search, { key: "Escape" });
  window.removeEventListener("keydown", onKeyDown);
  await vi.waitFor(() =>
    expect(screen.queryByLabelText("Search icons")).toBeNull(),
  );
  await vi.waitFor(() =>
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Icon: No icon" }),
    ),
  );
  // The page's own Escape listener sees the key already handled.
  expect(onKeyDown.mock.calls[0]?.[0].defaultPrevented).toBe(true);
});

test("No icon clears and Upload image closes the picker before asking for a file", async () => {
  const { onPick, onUpload } = await opened({ kind: "image", png: "AAAA" });
  fireEvent.click(screen.getByRole("button", { name: "Replace image…" }));
  expect(onUpload).toHaveBeenCalledOnce();
  expect(screen.queryByLabelText("Search icons")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Icon: / }));
  fireEvent.click(await screen.findByRole("button", { name: "No icon" }));
  expect(onPick).toHaveBeenCalledExactlyOnceWith(null);
});
