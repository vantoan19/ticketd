// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useContextMenuGuard } from "@/app/use-context-menu-guard";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { setSelectionMenuHandler } from "@/lib/context-menu-policy";

function Shell() {
  useContextMenuGuard();
  return (
    <main>
      <p>Chrome</p>
      <input aria-label="Title" />
      <iframe title="Preview" />
      <ContextMenuTarget label="T-1 actions" menu={() => null}>
        <button type="button">T-1</button>
      </ContextMenuTarget>
    </main>
  );
}

afterEach(() => {
  cleanup();
  setSelectionMenuHandler(null);
});

it("suppresses blank chrome, and only blank chrome and unhandled selections", () => {
  const handler = vi.fn();
  setSelectionMenuHandler(handler);
  const { unmount } = render(<Shell />);
  // fireEvent returns false when the event was prevented.
  expect(fireEvent.contextMenu(screen.getByText("Chrome"))).toBe(false);
  expect(fireEvent.contextMenu(screen.getByLabelText("Title"))).toBe(true);
  expect(fireEvent.contextMenu(screen.getByTitle("Preview"))).toBe(true);
  expect(
    fireEvent.contextMenu(screen.getByText("Chrome"), { shiftKey: true }),
  ).toBe(true);
  expect(
    fireEvent.contextMenu(screen.getByRole("button", { name: "T-1" })),
  ).toBe(false);
  expect(screen.getByRole("menu")).toBeTruthy();
  expect(handler).not.toHaveBeenCalled();
  unmount();
  expect(fireEvent.contextMenu(document.body)).toBe(true);
});

it("keeps the engine's menu on selected text in a window with no menu for it", () => {
  render(<Shell />);
  const text = screen.getByText("Chrome");
  window.getSelection()!.selectAllChildren(text);
  expect(fireEvent.contextMenu(text)).toBe(true);
  window.getSelection()!.removeAllRanges();
});
