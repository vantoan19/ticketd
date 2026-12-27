// @vitest-environment jsdom
import { useState } from "react";
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { renderWithReads } from "@/test/render-with-reads";
import type { Note } from "./api";
import { Whiteboards } from "./Whiteboards";

const BOARD = "board-1";
const note = (id: string, body: string, x: number): Note => ({
  id,
  board_id: BOARD,
  body,
  x,
  y: 100,
  width: 240,
  color: null,
  created_at: "2026-01-01T00:00:00Z",
});

window.ResizeObserver = class {
  constructor(private report: ResizeObserverCallback) {}
  observe(target: Element) {
    const contentRect = { width: 1200, height: 800 } as DOMRectReadOnly;
    this.report([{ target, contentRect } as ResizeObserverEntry], this);
  }
  unobserve() {}
  disconnect() {}
};
window.DOMMatrixReadOnly = class {
  m22 = 1;
} as unknown as typeof DOMMatrixReadOnly;
for (const [name, size] of [
  ["offsetWidth", 1200],
  ["offsetHeight", 800],
] as const)
  Object.defineProperty(HTMLElement.prototype, name, {
    configurable: true,
    get: () => size,
  });

let notes: Note[];
let groups: { id: string; name: string }[];
let calls: [string, Record<string, unknown>][];
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 100), note("n2", "Gift box", 400)];
  groups = [];
  calls = [];
  mockIPC((command, args) => {
    const sent = args as Record<string, unknown>;
    calls.push([command, sent]);
    if (command === "list_boards")
      return [{ id: BOARD, name: "Spring", created_at: "" }];
    if (command === "board_notes") return notes;
    if (command === "board_groups") return groups;
    if (command === "connect_notes") {
      const { from, to, connected } = sent as {
        from: string;
        to: string;
        connected: boolean;
      };
      notes = notes.map((item) =>
        item.id === from ? { ...item, connects: connected ? [to] : [] } : item,
      );
      return connected;
    }
    if (command === "group_notes") {
      groups = [{ id: "g1", name: "New group" }];
      notes = notes.map((item) => ({ ...item, group: "g1" }));
      return groups[0];
    }
    if (command === "rename_group") {
      groups = [{ id: "g1", name: sent["name"] as string }];
      return null;
    }
    if (command === "change_notes") {
      const { changes } = sent as {
        changes: { id: string; x?: number; y?: number; group?: string }[];
      };
      notes = notes.map((item) => {
        const change = changes.find((one) => one.id === item.id);
        if (!change) return item;
        const { group, ...moved } = change;
        return {
          ...item,
          ...moved,
          ...(group !== undefined && { group: group || null }),
        };
      });
      return notes;
    }
    return [];
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  clearMocks();
});

function Board() {
  const [board, setBoard] = useState<string | null>(BOARD);
  return (
    <TooltipProvider>
      <Whiteboards board={board} onBoard={setBoard} active />
    </TooltipProvider>
  );
}
const press = (key: string, more: object = {}) =>
  fireEvent.keyDown(document.body, { key, ...more });
const sent = (command: string) =>
  calls.filter(([name]) => name === command).map(([, args]) => args);
const open = async () => {
  renderWithReads(<Board />);
  await screen.findByText("Gift box");
};

it("connects two selected notes with L, removes it the same way and undoes", async () => {
  await open();
  press("a", { ctrlKey: true });
  press("l");
  await waitFor(() =>
    expect(sent("connect_notes")[0]).toMatchObject({
      from: "n1",
      to: "n2",
      connected: true,
    }),
  );
  const remove = await screen.findByRole("button", {
    name: "Remove connector",
  });
  expect(document.querySelector(".wb-wires .wb-hot")?.getAttribute("d")).toBe(
    "M340 500C368 500 368 500 396 500",
  );
  fireEvent.click(remove);
  await waitFor(() =>
    expect(sent("connect_notes")[1]).toMatchObject({ connected: false }),
  );
  press("z", { ctrlKey: true });
  await waitFor(() =>
    expect(sent("connect_notes")[2]).toMatchObject({ connected: true }),
  );
});

it("draws a connector from one note to another with the Connect tool", async () => {
  await open();
  press("l");
  const from = screen.getByText("Wrap the bowls");
  fireEvent.pointerDown(from, { button: 0, clientX: 120, clientY: 120 });
  fireEvent.pointerMove(window, { clientX: 420, clientY: 120 });
  fireEvent.pointerUp(window, { clientX: 420, clientY: 120 });
  await waitFor(() =>
    expect(sent("connect_notes")[0]).toMatchObject({ from: "n1", to: "n2" }),
  );
  await act(async () => {});

  // The same drag the other way takes that connector away, as L would.
  press("l");
  const to = screen.getByText("Gift box");
  fireEvent.pointerDown(to, { button: 0, clientX: 420, clientY: 120 });
  fireEvent.pointerMove(window, { clientX: 120, clientY: 120 });
  fireEvent.pointerUp(window, { clientX: 120, clientY: 120 });
  await waitFor(() =>
    expect(sent("connect_notes").slice(1)).toMatchObject([
      { from: "n1", to: "n2", connected: false },
    ]),
  );
});

it("groups a selection with ⌘G, names it, ungroups and undoes", async () => {
  await open();
  press("a", { ctrlKey: true });
  press("g", { ctrlKey: true });
  const name = await screen.findByRole("textbox", { name: "Group name" });
  fireEvent.change(name, { target: { value: "Before launch" } });
  fireEvent.keyDown(name, { key: "Enter" });
  fireEvent.blur(name);
  await screen.findByText("Before launch");
  fireEvent.click(await screen.findByRole("button", { name: "Ungroup" }));
  await waitFor(() => expect(screen.queryByText("Before launch")).toBeNull());
  press("z", { ctrlKey: true });
  await screen.findByText("Before launch");
});

it("draws around notes with the Group tool", async () => {
  await open();
  fireEvent.click(screen.getByRole("button", { name: "Group" }));
  const pane = document.querySelector(".react-flow__pane")!;
  fireEvent.pointerDown(pane, { button: 0, clientX: 50, clientY: 50 });
  fireEvent.pointerMove(window, { clientX: 700, clientY: 400 });
  fireEvent.pointerUp(window, { clientX: 700, clientY: 400 });
  await waitFor(() =>
    expect(sent("group_notes")[0]).toMatchObject({ ids: ["n1", "n2"] }),
  );
});

const grouped = () => {
  groups = [{ id: "g1", name: "Launch" }];
  notes = notes.map((item) => ({ ...item, group: "g1" }));
};

it.each([
  ["a double-click", (name: Element) => fireEvent.doubleClick(name)],
  [
    "the menu",
    (name: Element) => {
      fireEvent.contextMenu(name);
      fireEvent.click(screen.getByRole("menuitem", { name: "Rename group" }));
    },
  ],
])("renames a group from %s and undoes", async (_, start) => {
  grouped();
  await open();
  start(await screen.findByText("Launch"));
  const name = await screen.findByRole("textbox", { name: "Group name" });
  fireEvent.change(name, { target: { value: "After launch" } });
  fireEvent.keyDown(name, { key: "Enter" });
  fireEvent.blur(name);
  await screen.findByText("After launch");
  expect(sent("rename_group")).toHaveLength(1);
  press("z", { ctrlKey: true });
  await screen.findByText("Launch");
});

it("drags a group as one: its notes move together and one undo puts them back", async () => {
  grouped();
  await open();
  await screen.findByText("Launch");
  const places = () => notes.map(({ x, y, group }) => ({ x, y, group }));
  const before = places();
  const box = document.querySelector(".wb-group")!;
  fireEvent.pointerDown(box, { button: 0, clientX: 90, clientY: 80 });
  fireEvent.pointerMove(window, { clientX: 190, clientY: 180 });
  fireEvent.pointerUp(window, { clientX: 190, clientY: 180 });
  await waitFor(() => expect(sent("change_notes")).toHaveLength(1));
  const [a, b] = places();
  expect(a!.x).toBeGreaterThan(before[0]!.x);
  expect(a!.y).toBeGreaterThan(before[0]!.y);
  expect([b!.x - a!.x, b!.y - a!.y]).toEqual([300, 0]);
  expect([a!.group, b!.group]).toEqual(["g1", "g1"]);
  press("z", { ctrlKey: true });
  await waitFor(() => expect(places()).toEqual(before));
  expect(sent("change_notes")).toHaveLength(2);
});
