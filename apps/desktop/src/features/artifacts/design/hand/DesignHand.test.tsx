// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignViewer } from "../DesignViewer";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

const secret = "a".repeat(64);
const session = {
  url: `http://127.0.0.1:4000/p/${secret}/index.html`,
  origin: "http://127.0.0.1:4000",
  token: secret,
  nonce: secret,
  linkNonce: secret,
  pages: ["index.html"],
};
const design = {
  screens: ["Bag", "Payment", "Done"].map((title) => ({
    id: title,
    title,
    width: 340,
    height: 648,
    destination: { file: "index.html", query: "", hash: title },
  })),
  states: [],
  flows: [],
};

type Edit = { kind: string; [key: string]: unknown };

/** The desktop, keeping one draft as core would. */
function backend({ steps = [] as Edit[][], unreadable = false } = {}) {
  const kept: Edit[][] = [...steps];
  const calls: { command: string; input: Record<string, unknown> }[] = [];
  const hand = () =>
    kept.length
      ? {
          artifact_id: "a",
          version_id: "v",
          version_number: 1,
          carried_from: null,
          choices: [],
          by: null,
          was: {},
          buttons: [],
          steps: [...kept],
          redo: false,
        }
      : null;
  mockIPC((command, input) => {
    const given = (input ?? {}) as Record<string, unknown>;
    if (command.startsWith("design_hand"))
      calls.push({ command, input: given });
    if (command === "artifact_design") return { status: "ready", design };
    if (command === "open_artifact_preview") return session;
    if (command === "design_picture")
      return { status: "ready", url: "data:image/png;base64,AAAA" };
    if (command === "design_hand") {
      if (unreadable && kept.length) throw new Error("no");
      return hand();
    }
    if (command === "design_hand_keep") {
      kept.push(given.edits as Edit[]);
      return hand();
    }
    if (command === "design_hand_step") {
      if (given.back) kept.pop();
      return hand();
    }
    if (command === "design_hand_discard") {
      kept.length = 0;
      return null;
    }
    if (command === "design_hand_save") {
      kept.length = 0;
      return { status: "saved", version_id: "w", number: 2 };
    }
    return null;
  });
  const sent = (command: string) =>
    calls.filter((call) => call.command === command).map((call) => call.input);
  return { sent, kept };
}

/** A window of 1000 by 800 where every move is made at once. */
function room() {
  for (const side of ["clientWidth", "clientHeight"] as const)
    vi.spyOn(HTMLElement.prototype, side, "get").mockReturnValue(
      side === "clientWidth" ? 1000 : 800,
    );
  const media = window.matchMedia.bind(window);
  vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
    ...media(query),
    matches: query.includes("reduced-motion"),
  }));
}

const open = async (old = false) => {
  render(
    <TestReads>
      <DesignViewer artifactId="a" versionId="v" old={old} />
    </TestReads>,
  );
  await screen.findByRole("button", { name: "Payment" });
};
const canvas = () => document.querySelector<HTMLElement>(".design-canvas")!;
const name = (id: string) =>
  document.querySelector<HTMLElement>(
    `[data-screen="${id}"] .design-screen-name`,
  )!;
const editable = () =>
  waitFor(() => expect(canvas().dataset.hand).toBeDefined());

function drag(from: HTMLElement, dx: number, dy: number) {
  fireEvent.pointerDown(from, { button: 0, clientX: 100, clientY: 100 });
  fireEvent.pointerMove(window, {
    clientX: 100 + dx,
    clientY: 100 + dy,
    buttons: 1,
  });
  fireEvent.pointerUp(window, { clientX: 100 + dx, clientY: 100 + dy });
}

const pin = (id: string, x: number) => ({
  kind: "move",
  thing: "screen",
  id,
  from: null,
  to: { x, y: 0 },
});

describe("arranging a Design by hand", () => {
  beforeEach(room);
  afterEach(() => {
    cleanup();
    clearMocks();
    vi.restoreAllMocks();
  });

  it("lets go of a screen whose release was lost", async () => {
    const desk = backend();
    await open();
    await editable();
    fireEvent.pointerDown(name("Payment"), {
      button: 0,
      clientX: 100,
      clientY: 100,
    });
    fireEvent.pointerMove(window, { clientX: 100, clientY: 300, buttons: 1 });
    fireEvent.pointerMove(window, { clientX: 300, clientY: 500, buttons: 0 });
    fireEvent.pointerUp(window, { clientX: 300, clientY: 500 });

    await act(async () => {});
    expect(desk.kept).toEqual([]);
  });

  it("moves a screen by its name, says so, and saves a version", async () => {
    const desk = backend();
    await open();
    await editable();
    drag(name("Payment"), 0, 300);

    await screen.findByText("Moved Payment");
    // The first move writes where everything stands, so that nothing jumps.
    expect(desk.kept).toEqual([
      [
        pin("Bag", 0),
        pin("Payment", 420),
        pin("Done", 840),
        {
          kind: "move",
          thing: "screen",
          id: "Payment",
          from: { x: 420, y: 0 },
          to: { x: 420, y: expect.any(Number) },
        },
      ],
    ]);

    const at = () =>
      name("Payment").closest<HTMLElement>(".react-flow__node")!.style
        .transform;
    const moved = at();
    fireEvent.click(screen.getByRole("button", { name: "Save version" }));
    await screen.findByText("Saved as v2.");
    expect(desk.sent("design_hand_save")).toEqual([
      expect.objectContaining({ artifactId: "a", note: "Moved Payment" }),
    ]);
    // Nothing jumps back while the new version is on its way.
    expect(at()).toBe(moved);
  });

  it("moves only you when the drag starts on the screen itself", async () => {
    const desk = backend();
    await open();
    await editable();
    drag(screen.getByRole("button", { name: "Payment" }), 0, 300);
    expect(desk.sent("design_hand_keep")).toEqual([]);
  });

  it("undoes and redoes by the line and by the keys", async () => {
    const desk = backend();
    await open();
    await editable();
    drag(name("Payment"), 0, 300);
    await screen.findByText("Moved Payment");

    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(screen.queryByText("Moved Payment")).toBeNull());
    fireEvent.keyDown(canvas(), { key: "z", metaKey: true, shiftKey: true });
    await waitFor(() =>
      expect(desk.sent("design_hand_step")).toEqual([
        { artifactId: "a", back: true },
        { artifactId: "a", back: false },
      ]),
    );
  });

  const move = async () => {
    fireEvent.keyDown(
      screen.getByRole("button", { name: "More for Payment" }),
      { key: "Enter" },
    );
    fireEvent.click(await screen.findByRole("menuitem", { name: "Move" }));
  };

  it("puts a screen back when you leave a move by keyboard", async () => {
    const desk = backend();
    await open();
    await editable();
    await move();
    fireEvent.keyDown(canvas(), { key: "ArrowRight", shiftKey: true });
    fireEvent.keyDown(canvas(), { key: "Escape" });
    screen.getByText("Payment is back where it was.");
    expect(desk.kept).toEqual([]);
  });

  it("moves a screen from its menu with the arrows", async () => {
    const desk = backend();
    await open();
    await editable();
    await move();
    screen.getByText(/^Moving Payment/);
    fireEvent.keyDown(canvas(), { key: "ArrowRight", shiftKey: true });
    screen.getByText("Payment at 500 across, 0 down");
    fireEvent.keyDown(canvas(), { key: "ArrowDown" });
    screen.getByText("Payment at 500 across, 8 down");
    fireEvent.keyDown(canvas(), { key: "Enter" });
    await screen.findByText("Moved Payment");
    expect(desk.kept[0]?.at(-1)).toMatchObject({ to: { x: 500, y: 8 } });
  });

  it("adds a note where you double-click the free canvas", async () => {
    const desk = backend();
    await open();
    await editable();
    fireEvent.doubleClick(canvas(), { clientX: 20, clientY: 700 });
    const note = await screen.findByRole("textbox", { name: "Note" });
    note.textContent = "Ask five shoppers";
    fireEvent.blur(note);

    await screen.findByText("Added a note");
    expect(desk.kept[0]?.at(-1)).toMatchObject({
      kind: "add_note",
      text: "Ask five shoppers",
    });
    screen.getByRole("note", { name: "Note: Ask five shoppers" });
  });

  it("can always let go of edits that cannot be read", async () => {
    const { sent } = backend({ steps: [[pin("Bag", 5)]], unreadable: true });
    await open();

    fireEvent.click(await screen.findByRole("button", { name: "Discard" }));

    await waitFor(() => expect(sent("design_hand_discard")).toHaveLength(1));
    await editable();
    expect(screen.queryByRole("button", { name: "Discard" })).toBeNull();
  });

  it("edits nothing on an earlier version", async () => {
    const desk = backend({ steps: [[pin("Payment", 900)]] });
    await open(true);
    drag(name("Payment"), 0, 300);
    expect(canvas().dataset.hand).toBeUndefined();
    expect(screen.queryByText("Moved Payment")).toBeNull();
    expect(desk.sent("design_hand_keep")).toEqual([]);
  });
});
