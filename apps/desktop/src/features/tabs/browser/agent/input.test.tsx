// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  agentBrowserClient,
  type AgentBrowser,
} from "@/lib/api/agent-browsers";
import type { AgentBrowserInput } from "@/lib/api/bindings/AgentBrowserInput";
import { AgentBrowserPane } from "./AgentBrowserPane";
import { browser, fakeClient } from "./fake-client";
import { createInputQueue } from "./input-queue";
import "./page-keys";
import { AgentBrowserClientContext } from "./store";

afterEach(cleanup);

async function open(first: AgentBrowser) {
  const desktop = fakeClient([first]);
  render(
    <AgentBrowserClientContext value={desktop.client}>
      <AgentBrowserPane
        browserId="b1"
        agent={null}
        harness={{ id: "codex", name: "Codex" }}
        active
        onClose={() => {}}
      />
    </AgentBrowserClientContext>,
  );
  await screen.findByRole("toolbar");
  return {
    ...desktop,
    change: (over: Partial<AgentBrowser>) =>
      act(async () => desktop.change(browser(over))),
    sent: () => desktop.client.input.mock.calls.map((call) => call[2]),
  };
}

const page = () =>
  screen.queryByRole("textbox", {
    name: "Page, you have control. Press F6 to leave.",
  });

/** The pointer's place over a picture 200 wide and 100 high. */
function measured(element: Element) {
  vi.spyOn(element, "getBoundingClientRect").mockReturnValue({
    left: 0,
    top: 0,
    width: 200,
    height: 100,
  } as DOMRect);
}

describe("taking over", () => {
  it("lets nothing reach the page without control", async () => {
    const pane = await open(browser());
    fireEvent.mouseDown(screen.getByRole("img"));
    fireEvent.keyDown(screen.getByRole("img"), { key: "a", code: "KeyA" });
    fireEvent.wheel(screen.getByRole("img"), { deltaY: 100 });
    expect(page()).toBeNull();
    expect(pane.client.input).not.toHaveBeenCalled();
  });

  it("moves focus into the page, keeps every key from ticketd, and leaves by F6", async () => {
    const pane = await open(browser());
    const ticketd = vi.fn();
    window.addEventListener("keydown", ticketd, true);
    await userEvent.click(screen.getByRole("button", { name: "Take over" }));
    await pane.change({ holder: "person", number: 2 });
    expect(document.activeElement).toBe(page());

    const key = (init: KeyboardEventInit) => fireEvent.keyDown(page()!, init);
    expect(key({ key: "Tab", code: "Tab", keyCode: 9 })).toBe(false);
    key({ key: "Enter", code: "Enter", keyCode: 13 });
    key({ key: "k", code: "KeyK", keyCode: 75, ctrlKey: true });
    key({
      key: "@",
      code: "KeyQ",
      keyCode: 81,
      ctrlKey: true,
      altKey: true,
      modifierAltGraph: true,
    });
    // Windows' own, and the key that leaves, are not the page's.
    expect(key({ key: "F4", code: "F4", altKey: true })).toBe(true);
    key({ key: "F6", code: "F6" });
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Hand back" }),
    );
    expect(ticketd).not.toHaveBeenCalled();
    window.removeEventListener("keydown", ticketd, true);

    // Leaving releases what is still down.
    await vi.waitFor(() => expect(pane.sent()).toHaveLength(8));
    expect(pane.sent().slice(0, 4)).toMatchObject([
      { key: "Tab", down: true, text: null, number: 9 },
      { key: "Enter", text: "\r" },
      { key: "k", text: null, modifiers: 2 },
      { key: "@", text: "@", modifiers: 0 },
    ]);
    expect(pane.sent().slice(4)).toMatchObject(
      ["Tab", "Enter", "k", "@"].map((name) => ({ key: name, down: false })),
    );
    expect(pane.client.input.mock.calls[0]!.slice(0, 2)).toEqual(["b1", 2]);
  });

  it("sends places as parts of the picture, pasted text as text, and a release on blur", async () => {
    const pane = await open(browser({ holder: "person", number: 2 }));
    const surface = page()!.parentElement!;
    measured(surface);
    fireEvent.mouseDown(surface, {
      button: 0,
      buttons: 1,
      detail: 1,
      clientX: 50,
      clientY: 50,
    });
    fireEvent.paste(page()!, { clipboardData: { getData: () => "Birch" } });
    act(() => page()!.blur());
    await vi.waitFor(() => expect(pane.sent()).toHaveLength(3));
    expect(pane.sent()).toMatchObject([
      { kind: "mouse", action: "down", x: 0.25, y: 0.5, button: "left" },
      { kind: "text", text: "Birch" },
      { kind: "mouse", action: "up", x: 0.25, y: 0.5, button: "left" },
    ]);
  });

  it("drops a key that was held before the page had the focus", async () => {
    const pane = await open(browser({ holder: "person", number: 2 }));
    const enter = { key: "Enter", code: "Enter", keyCode: 13 };
    expect(fireEvent.keyDown(page()!, { ...enter, repeat: true })).toBe(false);
    fireEvent.keyDown(page()!, enter);
    fireEvent.keyDown(page()!, { ...enter, repeat: true });
    await vi.waitFor(() => expect(pane.sent()).toHaveLength(2));
    expect(pane.sent()).toMatchObject([{ repeats: false }, { repeats: true }]);
  });

  it("pastes inside the page what was copied there, until the focus leaves", async () => {
    const pane = await open(browser({ holder: "person", number: 2 }));
    const ctrl = (key: string) =>
      fireEvent.keyDown(page()!, {
        key,
        code: `Key${key.toUpperCase()}`,
        ctrlKey: true,
      });
    act(() => page()!.focus());
    // Left to the window, which pastes the person's clipboard.
    expect(ctrl("v")).toBe(true);
    ctrl("c");
    expect(ctrl("v")).toBe(false);
    act(() => page()!.blur());
    expect(ctrl("v")).toBe(true);
    await vi.waitFor(() => expect(pane.sent()).toHaveLength(4));
  });

  it("lets the box write a letter that a program typed", async () => {
    const pane = await open(browser({ holder: "person", number: 2 }));
    const typed = { key: "Unidentified", code: "", keyCode: 231 };
    expect(fireEvent.keyDown(page()!, typed)).toBe(true);
    fireEvent.input(page()!, { target: { value: "ệ" } });
    await vi.waitFor(() =>
      expect(pane.sent()).toEqual([{ kind: "text", text: "ệ" }]),
    );
  });

  it("keeps the mouse's Back button from ticketd", async () => {
    await open(browser({ holder: "person", number: 2 }));
    const ticketd = vi.fn();
    window.addEventListener("mouseup", ticketd);
    window.addEventListener("auxclick", ticketd);
    const surface = page()!.parentElement!;
    expect(fireEvent.mouseUp(surface, { button: 3 })).toBe(false);
    fireEvent(
      surface,
      new MouseEvent("auxclick", { bubbles: true, button: 3 }),
    );
    expect(ticketd).not.toHaveBeenCalled();
    window.removeEventListener("mouseup", ticketd);
    window.removeEventListener("auxclick", ticketd);
  });

  it("drops a late refusal silently, and passes on any other", async () => {
    const refusals = [
      { code: "not_yours", message: "Not yours." },
      { code: "failed", message: "It went wrong." },
    ];
    mockIPC(() => Promise.reject(refusals.shift()));
    const input: AgentBrowserInput = { kind: "text", text: "a" };
    await expect(agentBrowserClient.input("b1", 2, input)).resolves.toBe(
      undefined,
    );
    await expect(agentBrowserClient.input("b1", 2, input)).rejects.toThrow(
      "It went wrong.",
    );
    clearMocks();
  });

  it("sends one at a time, joins waiting moves and wheel turns, and drops nothing else", async () => {
    const sent: AgentBrowserInput[] = [];
    let done = () => {};
    const push = createInputQueue(
      (_, input) =>
        new Promise<void>((resolve) => {
          sent.push(input);
          done = resolve;
        }),
    );
    const move = (x: number): AgentBrowserInput => ({
      kind: "mouse",
      action: "move",
      x,
      y: 0,
      button: "none",
      buttons: 0,
      clicks: 0,
      modifiers: 0,
    });
    const wheel = (down: number): AgentBrowserInput => ({
      kind: "wheel",
      x: 0,
      y: 0,
      across: 0,
      down,
      modifiers: 0,
    });
    const text: AgentBrowserInput = { kind: "text", text: "a" };
    for (const input of [
      text,
      move(1),
      move(2),
      wheel(3),
      wheel(4),
      text,
      text,
    ])
      push(2, input);
    expect(sent).toHaveLength(1);
    for (let step = 0; step < 5; step++) await act(async () => done());
    expect(sent).toEqual([text, move(2), wheel(7), text, text]);
  });
});

describe("at actual size", () => {
  it("lands a click where it is seen in a scrolled view", async () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    vi.stubGlobal("createImageBitmap", async () => ({
      width: 1280,
      height: 720,
      close() {},
    }));
    const pane = await open(browser({ holder: "person" }));
    await vi.waitFor(() => expect(pane.client.watch).toHaveBeenCalled());
    await act(async () => pane.picture({ number: 1, jpeg: btoa("jpeg") }));
    await userEvent.click(
      await screen.findByRole("button", { name: "Actual size" }),
    );
    // What takes the pointer is part of what scrolls, so its box moves along.
    const surface = page()!.parentElement!;
    expect(surface.parentElement!.style.width).toBe("1280px");
    vi.spyOn(surface, "getBoundingClientRect").mockReturnValue({
      left: -600,
      top: -300,
      width: 1280,
      height: 720,
    } as DOMRect);
    fireEvent.mouseDown(surface, { button: 0, clientX: 40, clientY: 60 });
    await vi.waitFor(() =>
      expect(pane.sent()).toEqual([
        expect.objectContaining({ x: 640 / 1280, y: 360 / 720 }),
      ]),
    );
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });
});
