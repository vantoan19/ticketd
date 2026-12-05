// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useMenuParts } from "@/components/ui/menu-parts";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";

function Actions() {
  const { Item, kind } = useMenuParts();
  return <Item>{kind === "context" ? "Open" : "wrong kind"}</Item>;
}

function Row({ selected = false }: { selected?: boolean }) {
  return (
    <ContextMenuTarget
      label="T-1 actions"
      selected={selected}
      menu={() => <Actions />}
    >
      <button type="button">T-1</button>
    </ContextMenuTarget>
  );
}

afterEach(cleanup);

describe("ContextMenuTarget", () => {
  it("opens at a right-click and rings the record until it closes", () => {
    render(<Row />);
    const row = screen.getByRole("button", { name: "T-1" });
    fireEvent.contextMenu(row);
    expect(screen.getByRole("menu", { name: "T-1 actions" })).toBeTruthy();
    expect(row.getAttribute("data-ctx-target")).toBe("row");
    expect(document.body.dataset.ctxOpen).toBe("");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(row.hasAttribute("data-ctx-target")).toBe(false);
    expect(document.body.dataset.ctxOpen).toBeUndefined();
  });

  it("opens from Shift+F10 and leaves a selected record unringed", () => {
    render(<Row selected />);
    const row = screen.getByRole("button", { name: "T-1" });
    row.focus();
    fireEvent.keyDown(row, { key: "F10", shiftKey: true });
    expect(screen.getByRole("menuitem", { name: "Open" })).toBeTruthy();
    expect(row.hasAttribute("data-ctx-target")).toBe(false);
  });
});
