// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useCommandKeys } from "@/app/use-command-keys";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";

afterEach(cleanup);

it("pauses single-key commands while a right-click menu is open", () => {
  const ticketAction = vi.fn(() => false);
  function Shell() {
    useCommandKeys(
      () => {},
      () => {},
      ticketAction,
    );
    return (
      <ContextMenuTarget label="T-1 actions" menu={() => null}>
        <button type="button">T-1</button>
      </ContextMenuTarget>
    );
  }
  render(<Shell />);
  fireEvent.keyDown(document.body, { key: "s" });
  expect(ticketAction).toHaveBeenCalledTimes(1);
  ticketAction.mockClear();

  fireEvent.contextMenu(screen.getByRole("button", { name: "T-1" }));
  expect(screen.getByRole("menu")).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "s" });
  fireEvent.keyDown(document.body, { key: "g" });
  expect(ticketAction).not.toHaveBeenCalled();

  fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
  fireEvent.keyDown(document.body, { key: "s" });
  expect(ticketAction).toHaveBeenCalledTimes(1);
});
