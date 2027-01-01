// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { createPortal } from "react-dom";
import { useMenuParts } from "@/components/ui/menu-parts";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { setSelectionMenuHandler } from "@/lib/context-menu-policy";
import { guardContextMenu } from "@/lib/context-menu-policy";

function Actions() {
  const { Item, kind } = useMenuParts();
  return <Item>{kind === "context" ? "Open" : "wrong kind"}</Item>;
}

function Row({
  selected = false,
  children,
}: {
  selected?: boolean;
  children?: React.ReactNode;
}) {
  return (
    <ContextMenuTarget
      label="T-1 actions"
      selected={selected}
      menu={() => <Actions />}
    >
      <div tabIndex={0} role="row" aria-label="T-1">
        <svg aria-hidden="true" />
        T-1
        {children}
      </div>
    </ContextMenuTarget>
  );
}

afterEach(() => {
  cleanup();
  setSelectionMenuHandler(null);
  window.getSelection()?.removeAllRanges();
  vi.unstubAllGlobals();
});

// An open menu hides the page from the accessibility tree.
const row = () => screen.getByRole("row", { name: "T-1", hidden: true });

describe("ContextMenuTarget", () => {
  it("opens at a right-click and rings the record until it closes", () => {
    render(<Row />);
    fireEvent.contextMenu(row());
    expect(screen.getByRole("menu", { name: "T-1 actions" })).toBeTruthy();
    expect(row().getAttribute("data-ctx-target")).toBe("row");
    expect(document.body.dataset.ctxOpen).toBe("");
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(row().hasAttribute("data-ctx-target")).toBe(false);
    expect(document.body.dataset.ctxOpen).toBeUndefined();
  });

  it("clears the ring and the body flag when the record unmounts while open", () => {
    const { unmount } = render(<Row />);
    fireEvent.contextMenu(row());
    expect(document.body.dataset.ctxOpen).toBe("");
    unmount();
    expect(document.body.dataset.ctxOpen).toBeUndefined();
    expect(document.querySelector("[data-ctx-target]")).toBeNull();
  });

  it("opens from Shift+F10 on the first row and leaves a selected record unringed", async () => {
    render(<Row selected />);
    row().focus();
    fireEvent.keyDown(row(), { key: "F10", shiftKey: true });
    const item = screen.getByRole("menuitem", { name: "Open" });
    await act(async () => {});
    expect(document.activeElement).toBe(item);
    expect(row().hasAttribute("data-ctx-target")).toBe(false);
  });

  it("opens from Shift+F10 on a control inside the record, with the first row ready", async () => {
    render(
      <Row>
        <button type="button">Open T-1</button>
        <input aria-label="Rename" />
      </Row>,
    );
    const inner = screen.getByRole("button", { name: "Open T-1" });
    inner.focus();
    fireEvent.keyDown(inner, { key: "F10", shiftKey: true });
    const item = screen.getByRole("menuitem", { name: "Open" });
    await act(async () => {});
    expect(document.activeElement).toBe(item);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await act(async () => {});
    // A text field inside the record keeps the key for itself.
    const field = screen.getByRole("textbox", { name: "Rename" });
    field.focus();
    fireEvent.keyDown(field, { key: "F10", shiftKey: true });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("opens from the ContextMenu key and returns focus to the record on Escape", async () => {
    render(<Row />);
    row().focus();
    fireEvent.keyDown(row(), { key: "ContextMenu" });
    expect(screen.getByRole("menu")).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    await act(async () => {});
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(row());
  });

  it("does not open twice when the ContextMenu key also fires a native contextmenu", () => {
    const opened = vi.fn();
    render(
      <ContextMenuTarget
        label="T-1 actions"
        menu={() => <Actions />}
        onOpenChange={opened}
      >
        <div tabIndex={0} role="row" aria-label="T-1" />
      </ContextMenuTarget>,
    );
    row().focus();
    fireEvent.keyDown(row(), { key: "ContextMenu" });
    const echo = fireEvent.contextMenu(row(), { clientX: 0, clientY: 0 });
    expect(echo).toBe(false);
    expect(opened.mock.calls).toEqual([[true]]);
    expect(screen.getAllByRole("menu")).toHaveLength(1);
  });

  it("keeps the native menu in an input inside a record and does not open", () => {
    render(
      <Row>
        <input aria-label="Title" />
      </Row>,
    );
    const notPrevented = fireEvent.contextMenu(
      screen.getByRole("textbox", { name: "Title" }),
    );
    expect(notPrevented).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(row().hasAttribute("data-ctx-target")).toBe(false);
  });

  it("passes a development Shift+Right-click through, but opens without Shift", () => {
    render(<Row />);
    expect(fireEvent.contextMenu(row(), { shiftKey: true })).toBe(true);
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.contextMenu(row());
    expect(screen.getByRole("menu")).toBeTruthy();
  });

  it("routes a read-only text selection to the selection menu instead of the record", () => {
    const handler = vi.fn();
    setSelectionMenuHandler(handler);
    render(<Row />);
    const range = document.createRange();
    range.selectNodeContents(row());
    window.getSelection()?.addRange(range);
    expect(fireEvent.contextMenu(row())).toBe(false);
    expect(screen.queryByRole("menu")).toBeNull();
    expect(handler).toHaveBeenCalledTimes(1);
    expect(handler.mock.calls[0]?.[1]).toContain("T-1");
  });

  it("still opens the record when no selection menu is registered", () => {
    render(<Row />);
    const range = document.createRange();
    range.selectNodeContents(row());
    window.getSelection()?.addRange(range);
    fireEvent.contextMenu(row());
    expect(screen.getByRole("menu")).toBeTruthy();
  });

  it("opens before the window guard, which then leaves the event alone", () => {
    const window$ = vi.fn((event: MouseEvent) =>
      guardContextMenu(event, false),
    );
    window.addEventListener("contextmenu", window$);
    try {
      render(<Row />);
      const bubbled = fireEvent.contextMenu(row());
      expect(bubbled).toBe(false);
      expect(screen.getByRole("menu")).toBeTruthy();
      expect(window$).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener("contextmenu", window$);
    }
  });

  it("leaves a dialog opened from inside the record alone", () => {
    render(
      <Row>
        {createPortal(<button type="button">Play</button>, document.body)}
      </Row>,
    );
    const play = screen.getByRole("button", { name: "Play" });
    fireEvent.contextMenu(play);
    fireEvent.keyDown(play, { key: "ContextMenu" });
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.contextMenu(row());
    expect(screen.getByRole("menu", { name: "T-1 actions" })).toBeTruthy();
  });

  it("a disabled target falls through to the guard, which suppresses it", () => {
    const guard = (event: MouseEvent) => guardContextMenu(event, false);
    window.addEventListener("contextmenu", guard);
    try {
      render(
        <ContextMenuTarget label="x" menu={() => <Actions />} disabled>
          <div role="row" aria-label="T-1" />
        </ContextMenuTarget>,
      );
      expect(fireEvent.contextMenu(row())).toBe(false);
      expect(screen.queryByRole("menu")).toBeNull();
    } finally {
      window.removeEventListener("contextmenu", guard);
    }
  });

  it("builds its rows only while the menu is open", () => {
    const menu = vi.fn(() => <Actions />);
    render(
      <ContextMenuTarget label="x" menu={menu}>
        <div role="row" aria-label="T-1" />
      </ContextMenuTarget>,
    );
    expect(menu).not.toHaveBeenCalled();
    fireEvent.contextMenu(row());
    expect(menu).toHaveBeenCalled();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

function Rich({ indicators }: { indicators: boolean }) {
  const { Item, Sub, SubTrigger, SubContent, Shortcut, Meta, CheckboxItem } =
    useMenuParts();
  return (
    <>
      <Item>
        Open
        <Shortcut>↵</Shortcut>
      </Item>
      <Item>
        Snooze
        <Meta>2 of 3</Meta>
      </Item>
      {indicators && (
        <CheckboxItem checked onCheckedChange={() => {}}>
          Pinned
        </CheckboxItem>
      )}
      <Sub>
        <SubTrigger>
          Status
          <Shortcut>S</Shortcut>
        </SubTrigger>
        <SubContent indicators>
          <Item>Todo</Item>
          <Item>Done</Item>
        </SubContent>
      </Sub>
    </>
  );
}

function Rich$({ indicators }: { indicators: boolean }) {
  return (
    <ContextMenuTarget
      label="T-1 actions"
      indicators={indicators}
      menu={() => <Rich indicators={indicators} />}
    >
      <div role="row" aria-label="T-1" />
    </ContextMenuTarget>
  );
}

describe("indicator column", () => {
  it("reserves it on every row of a level that has a chevron or check", () => {
    render(<Rich$ indicators />);
    fireEvent.contextMenu(row());
    const menu = screen.getByRole("menu");
    for (const name of ["Open", "Snooze", "Pinned", "Status"]) {
      const el = within(menu).getByRole(
        name === "Pinned" ? "menuitemcheckbox" : "menuitem",
        { name: new RegExp(name) },
      );
      expect(el.className, name).toContain("pr-7.5");
    }
  });

  it("leaves it out when the level has none", () => {
    render(<Rich$ indicators={false} />);
    fireEvent.contextMenu(row());
    const open = screen.getByRole("menuitem", { name: /^Open/ });
    expect(open.className).not.toContain("pr-7.5");
    expect(within(open).getByText("↵").getAttribute("data-slot")).toBe(
      "dropdown-menu-shortcut",
    );
    expect(screen.getByText("2 of 3").getAttribute("data-slot")).toBe(
      "context-menu-meta",
    );
  });
});

describe("keyboard placement", () => {
  function stubGeometry(rowBox: { top: number; bottom: number }, menu: number) {
    vi.stubGlobal("innerHeight", 800);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
      function (this: HTMLElement) {
        const isMenu = this.getAttribute("role") === "menu";
        const top = isMenu ? 0 : rowBox.top;
        const height = isMenu ? menu : rowBox.bottom - rowBox.top;
        return new DOMRect(10, top, isMenu ? 256 : 300, height);
      },
    );
  }
  function openByKey(): number[] {
    render(<Row />);
    const ys: number[] = [];
    row().addEventListener("contextmenu", (e) => ys.push(e.clientY));
    row().focus();
    fireEvent.keyDown(row(), { key: "F10", shiftKey: true });
    return ys;
  }
  afterEach(() => vi.restoreAllMocks());

  it("opens below the row when the menu fits there", () => {
    stubGeometry({ top: 100, bottom: 128 }, 300);
    expect(openByKey()).toEqual([128]);
  });

  it("opens above the row, its bottom on the row's top, near the window bottom", () => {
    stubGeometry({ top: 700, bottom: 728 }, 300);
    expect(openByKey()).toEqual([728, 400]);
    expect(screen.getByRole("menu")).toBeTruthy();
  });

  it("takes the roomier side and caps the height when it fits neither", () => {
    stubGeometry({ top: 700, bottom: 728 }, 900);
    expect(openByKey()).toEqual([728, 16]);
    expect(screen.getByRole("menu").style.maxHeight).toContain("684px");
  });

  it("opens a right-click at the pointer, unplaced", () => {
    stubGeometry({ top: 700, bottom: 728 }, 300);
    render(<Row />);
    const ys: number[] = [];
    row().addEventListener("contextmenu", (e) => ys.push(e.clientY));
    fireEvent.contextMenu(row(), { clientX: 20, clientY: 710 });
    expect(ys).toEqual([710]);
  });
});

describe("narrow windows", () => {
  function setWidth(width: number) {
    vi.stubGlobal("innerWidth", width);
  }

  it("opens a submenu in place of its menu, under a back row, and Back returns", async () => {
    setWidth(500);
    render(<Rich$ indicators />);
    fireEvent.contextMenu(row());
    const trigger = screen.getByRole("menuitem", { name: /^Status/ });
    fireEvent.pointerMove(trigger, { pointerType: "mouse" });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 150));
    });
    // Hover never drills in.
    expect(screen.queryByRole("menuitem", { name: "Todo" })).toBeNull();
    fireEvent.click(trigger);
    const back = await screen.findByRole("menuitem", {
      name: "Back to Status",
    });
    expect(back.textContent).toBe("Status");
    expect(screen.getByRole("menuitem", { name: "Todo" })).toBeTruthy();
    const parent = document.querySelector('[data-slot="context-menu-content"]');
    expect(parent?.hasAttribute("data-covered")).toBe(true);
    fireEvent.click(back);
    await act(async () => {});
    expect(screen.queryByRole("menuitem", { name: "Todo" })).toBeNull();
    expect(parent?.hasAttribute("data-covered")).toBe(false);
    expect(document.activeElement).toBe(trigger);
    expect(screen.getByRole("menu")).toBeTruthy();
  });

  function Choice({ current }: { current: string | null }) {
    const { Sub, SubTrigger, SubContent, RadioGroup, RadioItem } =
      useMenuParts();
    return (
      <Sub>
        <SubTrigger>Status</SubTrigger>
        <SubContent indicators>
          <RadioGroup value={current ?? ""}>
            <RadioItem value="todo">Todo</RadioItem>
            <RadioItem value="doing">In progress</RadioItem>
          </RadioGroup>
        </SubContent>
      </Sub>
    );
  }

  function openChoice(current: string | null) {
    render(
      <ContextMenuTarget
        label="T-1 actions"
        indicators
        menu={() => <Choice current={current} />}
      >
        <div role="row" aria-label="T-1" />
      </ContextMenuTarget>,
    );
    fireEvent.contextMenu(row());
    return screen.getByRole("menuitem", { name: /^Status/ });
  }

  const highlighted = (el: HTMLElement) =>
    el.hasAttribute("data-highlighted") &&
    el.querySelector('[data-slot="highlight"], .ui-glide') !== null;

  it.each([
    ["a click", (t: HTMLElement) => fireEvent.click(t)],
    ["Enter", (t: HTMLElement) => fireEvent.keyDown(t, { key: "Enter" })],
    [
      "ArrowRight",
      (t: HTMLElement) => fireEvent.keyDown(t, { key: "ArrowRight" }),
    ],
  ])(
    "focuses the current choice, with its fill, after %s",
    async (_n, open) => {
      setWidth(480);
      const trigger = openChoice("doing");
      trigger.focus();
      open(trigger);
      const current = await screen.findByRole("menuitemradio", {
        name: "In progress",
      });
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 50));
      });
      expect(document.activeElement).toBe(current);
      expect(highlighted(current)).toBe(true);
    },
  );

  it("focuses the back row, with its fill, when nothing is current", async () => {
    setWidth(480);
    const trigger = openChoice(null);
    fireEvent.click(trigger);
    const back = await screen.findByRole("menuitem", {
      name: "Back to Status",
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(document.activeElement).toBe(back);
    expect(highlighted(back)).toBe(true);
  });

  it("opens beside the menu with no back row in a wide window", async () => {
    setWidth(1200);
    render(<Rich$ indicators />);
    fireEvent.contextMenu(row());
    fireEvent.click(screen.getByRole("menuitem", { name: /^Status/ }));
    expect(await screen.findByRole("menuitem", { name: "Todo" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: /^Back to/ })).toBeNull();
  });

  it("clears data-covered on the parent menu if the window widens past 560px while a submenu is open", async () => {
    setWidth(500);
    render(<Rich$ indicators />);
    fireEvent.contextMenu(row());
    fireEvent.click(screen.getByRole("menuitem", { name: /^Status/ }));
    await screen.findByRole("menuitem", { name: "Todo" });
    const parent = document.querySelector('[data-slot="context-menu-content"]');
    expect(parent?.hasAttribute("data-covered")).toBe(true);
    setWidth(800);
    act(() => {
      window.dispatchEvent(new Event("resize"));
    });
    expect(parent?.hasAttribute("data-covered")).toBe(false);
  });
});
