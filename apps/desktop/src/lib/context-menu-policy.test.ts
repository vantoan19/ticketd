// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  dropPressSelection,
  forgetPointerPress,
  guardContextMenu,
  isEditableTarget,
  notePointerPress,
  openSelectionMenu,
  routeContextMenu,
  selectedProse,
  setSelectionMenuHandler,
} from "@/lib/context-menu-policy";

function el(html: string) {
  const host = document.createElement("div");
  host.innerHTML = html;
  document.body.append(host);
  return host;
}

afterEach(() => {
  document.body.innerHTML = "";
  setSelectionMenuHandler(null);
  window.getSelection()?.removeAllRanges();
});

const base = { shiftKey: false, dev: false };

describe("routeContextMenu precedence", () => {
  it("keeps an isolated preview frame untouched, first of all", () => {
    const host = el(`<iframe></iframe>`);
    expect(
      routeContextMenu({
        ...base,
        dev: true,
        shiftKey: true,
        target: host.querySelector("iframe"),
        selectionText: "x",
        record: true,
      }),
    ).toEqual({ kind: "preview" });
  });

  it.each([
    ["input", `<input type="text" />`, "input"],
    ["search input", `<input type="search" />`, "input"],
    ["textarea", `<textarea></textarea>`, "textarea"],
    ["contenteditable", `<div contenteditable="true"><b>x</b></div>`, "b"],
    [
      "Plate",
      `<div data-slate-editor="true" contenteditable="true" role="textbox"><p>x</p></div>`,
      "p",
    ],
    [
      "CodeMirror",
      `<div class="cm-editor"><div class="cm-content" contenteditable="true" role="textbox"><div class="cm-line">x</div></div></div>`,
      ".cm-line",
    ],
  ])("lets %s keep the native menu, even inside a record", (_n, html, sel) => {
    const host = el(html);
    expect(
      routeContextMenu({
        ...base,
        target: host.querySelector(sel),
        selectionText: "picked",
        record: true,
        dev: true,
        shiftKey: true,
      }),
    ).toEqual({ kind: "native-edit" });
  });

  it.each([
    [
      "Plate",
      `<div data-slate-editor="true" contenteditable="false" role="textbox"><p>x</p></div>`,
      "p",
    ],
    [
      "CodeMirror",
      `<div class="cm-editor"><div class="cm-content" contenteditable="false" role="textbox"><div class="cm-line">x</div></div></div>`,
      ".cm-line",
    ],
  ])(
    "treats a read-only %s as prose, so its selection gets the selection menu",
    (_n, html, sel) => {
      const host = el(html);
      expect(
        routeContextMenu({
          ...base,
          target: host.querySelector(sel),
          selectionText: "picked",
          record: true,
        }),
      ).toEqual({ kind: "selection", text: "picked" });
    },
  );

  it("does not treat a checkbox or button input as editable text", () => {
    const host = el(`<input type="checkbox" />`);
    expect(isEditableTarget(host.querySelector("input"))).toBe(false);
  });

  it("passes Shift+Right-click through to Inspect in development only", () => {
    const host = el(`<p>text</p>`);
    const target = host.querySelector("p");
    const input = { target, shiftKey: true, selectionText: "x", record: true };
    expect(routeContextMenu({ ...input, dev: true })).toEqual({
      kind: "dev-inspect",
    });
    expect(routeContextMenu({ ...input, dev: false })).toEqual({
      kind: "selection",
      text: "x",
    });
    expect(routeContextMenu({ ...input, dev: true, shiftKey: false })).toEqual({
      kind: "selection",
      text: "x",
    });
  });

  it("routes a prose selection before a record, a record before suppress", () => {
    const target = el(`<p>x</p>`).querySelector("p");
    expect(
      routeContextMenu({ ...base, target, selectionText: "hi", record: true }),
    ).toEqual({ kind: "selection", text: "hi" });
    expect(routeContextMenu({ ...base, target, record: true })).toEqual({
      kind: "record",
    });
    expect(routeContextMenu({ ...base, target, selectionText: "  " })).toEqual({
      kind: "suppress",
    });
    expect(routeContextMenu({ ...base, target: null })).toEqual({
      kind: "suppress",
    });
  });
});

describe("selectedProse", () => {
  it("ignores a selection the right-click itself made (macOS selects the word)", () => {
    const host = el(`<p id="a">Hello world</p>`);
    const a = host.querySelector("#a")!;
    notePointerPress({ button: 2 }); // nothing selected when the button went down
    const range = document.createRange();
    range.selectNodeContents(a);
    window.getSelection()?.addRange(range);
    expect(selectedProse(window.getSelection(), a)).toBe("");
    notePointerPress({ button: 2 }); // selected before this right-click
    expect(selectedProse(window.getSelection(), a)).toBe("Hello world");
    notePointerPress({ button: 0 });
  });

  it("treats Control+click as a secondary click (macOS selects the word for it too)", () => {
    const host = el(`<p id="a">Hello world</p>`);
    const a = host.querySelector("#a")!;
    notePointerPress({ button: 0, ctrlKey: true });
    const range = document.createRange();
    range.selectNodeContents(a);
    window.getSelection()?.addRange(range);
    expect(selectedProse(window.getSelection(), a)).toBe("");
    notePointerPress({ button: 0 });
  });

  it("drops only the word selection the secondary click itself made", () => {
    const host = el(`<p id="a">Hello world</p>`);
    const a = host.querySelector("#a")!;
    const select = () => {
      const range = document.createRange();
      range.selectNodeContents(a);
      window.getSelection()?.addRange(range);
    };
    notePointerPress({ button: 2 }); // nothing selected when the button went down
    select();
    dropPressSelection();
    expect(window.getSelection()?.isCollapsed).toBe(true);
    notePointerPress({ button: 2 }); // the person's own selection stays
    select();
    notePointerPress({ button: 2 });
    dropPressSelection();
    expect(String(window.getSelection())).toBe("Hello world");
    notePointerPress({ button: 0 });
  });

  it("reads the live selection once a key is pressed after the click", () => {
    const host = el(`<p id="a">Hello world</p>`);
    const a = host.querySelector("#a")!;
    notePointerPress({ button: 2 }); // nothing selected at the right-click
    const range = document.createRange();
    range.selectNodeContents(a);
    window.getSelection()?.addRange(range); // then selected with Shift+arrows
    forgetPointerPress(); // the shell guard runs this on every keydown
    expect(selectedProse(window.getSelection(), a)).toBe("Hello world");
  });

  it("reads a non-collapsed selection that touches the clicked element", () => {
    const host = el(`<p id="a">Hello world</p><p id="b">Other</p>`);
    const a = host.querySelector("#a")!;
    const range = document.createRange();
    range.selectNodeContents(a);
    window.getSelection()?.addRange(range);
    expect(selectedProse(window.getSelection(), a.firstElementChild ?? a)).toBe(
      "Hello world",
    );
    expect(selectedProse(window.getSelection(), host.querySelector("#b"))).toBe(
      "",
    );
  });

  it("ignores a collapsed selection and a selection inside editable text", () => {
    const host = el(`<div contenteditable="true">typed</div>`);
    const range = document.createRange();
    range.selectNodeContents(host.firstElementChild!);
    window.getSelection()?.addRange(range);
    expect(selectedProse(window.getSelection(), null)).toBe("");
    window.getSelection()?.removeAllRanges();
    expect(selectedProse(window.getSelection(), null)).toBe("");
  });
});

describe("selection hand-off and the guard", () => {
  function contextmenu(target: Element, init: MouseEventInit = {}) {
    const event = new MouseEvent("contextmenu", {
      bubbles: true,
      cancelable: true,
      ...init,
    });
    target.dispatchEvent(event);
    return event;
  }

  it("calls the registered handler, and only that one", () => {
    const first = vi.fn();
    const second = vi.fn();
    const event = new MouseEvent("contextmenu");
    expect(openSelectionMenu(event, "t")).toBe(false);
    setSelectionMenuHandler(first);
    setSelectionMenuHandler(second);
    expect(openSelectionMenu(event, "t")).toBe(true);
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledWith(event, "t");
  });

  it("prevents blank chrome, opens the selection menu, and leaves native routes alone", () => {
    const host = el(
      `<p id="p">Read only</p><input id="i" /><iframe id="f"></iframe><main id="m"></main>`,
    );
    const handler = vi.fn();
    setSelectionMenuHandler(handler);
    const onContextMenu = (event: MouseEvent) => guardContextMenu(event, true);
    window.addEventListener("contextmenu", onContextMenu);
    try {
      expect(contextmenu(host.querySelector("#m")!).defaultPrevented).toBe(
        true,
      );
      expect(contextmenu(host.querySelector("#i")!).defaultPrevented).toBe(
        false,
      );
      expect(contextmenu(host.querySelector("#f")!).defaultPrevented).toBe(
        false,
      );
      expect(
        contextmenu(host.querySelector("#m")!, { shiftKey: true })
          .defaultPrevented,
      ).toBe(false);
      const range = document.createRange();
      range.selectNodeContents(host.querySelector("#p")!);
      window.getSelection()?.addRange(range);
      const event = contextmenu(host.querySelector("#p")!);
      expect(event.defaultPrevented).toBe(true);
      expect(handler).toHaveBeenCalledWith(event, "Read only");
    } finally {
      window.removeEventListener("contextmenu", onContextMenu);
    }
  });

  it("does nothing to an event something else already handled", () => {
    const host = el(`<main id="m"></main>`);
    const handler = vi.fn();
    setSelectionMenuHandler(handler);
    const event = new MouseEvent("contextmenu", { cancelable: true });
    event.preventDefault();
    Object.defineProperty(event, "target", { value: host.firstElementChild });
    guardContextMenu(event, false);
    expect(handler).not.toHaveBeenCalled();
  });

  it("never prevents on the preview iframe element itself", () => {
    const host = el(`<iframe id="f"></iframe>`);
    const event = new MouseEvent("contextmenu", { cancelable: true });
    Object.defineProperty(event, "target", { value: host.firstElementChild });
    guardContextMenu(event, false);
    expect(event.defaultPrevented).toBe(false);
  });
});
