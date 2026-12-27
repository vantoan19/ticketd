// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it } from "vitest";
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

// The canvas draws only what is in sight, so it needs a size.
for (const [name, size] of [
  ["offsetWidth", 1200],
  ["offsetHeight", 800],
] as const)
  Object.defineProperty(HTMLElement.prototype, name, {
    configurable: true,
    get: () => size,
  });

let notes: Note[];
let calls: [string, Record<string, unknown>][];
Element.prototype.scrollIntoView = () => {};
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 100), note("n2", "Gift **box**", 400)];
  calls = [];
  mockIPC((command, args) => {
    const sent = (args ?? {}) as Record<string, unknown>;
    calls.push([command, sent]);
    if (command === "list_boards")
      return [{ id: BOARD, name: "Spring", created_at: "" }];
    if (command === "board_notes")
      return sent["boardId"] === BOARD ? notes : [];
    if (command === "search_whiteboards")
      return {
        boards: [],
        notes: [
          {
            id: "n2",
            board_id: BOARD,
            board: "Spring",
            line: "Gift box",
            changed_at: "2026-01-01T00:00:00Z",
            tags: [],
          },
        ],
      };
    if (command === "move_notes")
      return {
        board_id: "made",
        board_name: "Launch",
        created: true,
        before: [{ id: "n1", board_id: BOARD, x: 100, y: 100, group: null }],
        after: [{ id: "n1", board_id: "made", x: 84, y: 64, group: null }],
        cut: [],
      };
    return null;
  });
});
afterEach(() => {
  cleanup();
  clearMocks();
});

function Page({ start }: { start: string | null }) {
  const [board, setBoard] = useState(start);
  return (
    <TooltipProvider>
      <button onClick={() => setBoard(null)}>gallery</button>
      <Whiteboards board={board} onBoard={setBoard} active />
    </TooltipProvider>
  );
}
const sent = (command: string) =>
  calls.filter(([name]) => name === command).map(([, input]) => input);
const marks = () =>
  [...document.querySelectorAll("mark")].map((mark) => mark.textContent);

it("searches, opens a result at its note and keeps the search", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start={null} />);
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("box");
  await user.click(await screen.findByRole("button", { name: /Gift box/ }));
  await waitFor(() => expect(marks()).toEqual(["box"]));
  await user.click(screen.getByRole("button", { name: "gallery" }));
  await screen.findByRole("button", { name: /Gift box/ });
  expect(
    screen.getByRole<HTMLInputElement>("textbox", {
      name: "Search boards and notes",
    }).value,
  ).toBe("box");
});

it("finds a note on the board, moves it and undoes the move", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start={BOARD} />);
  await screen.findByText("Wrap the bowls");
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("bowls{Enter}");
  await waitFor(() => expect(marks()).toEqual(["bowls"]));

  await user.click(screen.getByRole("button", { name: "More actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: "Move to board…" }),
  );
  await user.type(
    await screen.findByRole("combobox", { name: "Boards" }),
    "Launch",
  );
  await user.click(screen.getByRole("option", { name: "Create “Launch”" }));
  await screen.findByText("Moved the note to Launch");
  expect(sent("move_notes")).toMatchObject([
    { ids: ["n1"], target: { kind: "new", name: "Launch" } },
  ]);
  const line = screen.getByRole("status");
  await user.click(within(line).getByRole("button", { name: "Undo" }));
  await waitFor(() =>
    expect(sent("set_note_move")).toMatchObject([{ undone: true }]),
  );
});
