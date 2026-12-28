// @vitest-environment jsdom
import { useState } from "react";
import {
  cleanup,
  fireEvent,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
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
/** The note "n1" is on the board a move made. */
let moved: boolean;
Element.prototype.scrollIntoView = () => {};
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 100), note("n2", "Gift **box**", 400)];
  calls = [];
  moved = false;
  mockIPC((command, args) => {
    const sent = (args ?? {}) as Record<string, unknown>;
    calls.push([command, sent]);
    if (command === "list_boards")
      return [
        { id: BOARD, name: "Spring", created_at: "" },
        ...(moved ? [{ id: "made", name: "Launch", created_at: "" }] : []),
      ];
    if (command === "board_notes")
      return notes
        .map((item) =>
          moved && item.id === "n1" ? { ...item, board_id: "made" } : item,
        )
        .filter((item) => item.board_id === sent["boardId"]);
    if (command === "list_note_tags")
      return [{ name: "paper", color: "teal", grouped: false, used: true }];
    if (command === "set_note_move") moved = !sent["undone"];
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
          {
            id: "n1",
            board_id: BOARD,
            board: "Spring",
            line: "Paper boxes",
            changed_at: "2026-01-01T00:00:00Z",
            tags: ["paper"],
          },
        ],
      };
    if (command === "move_notes") moved = true;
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

it("returns to the results where they were scrolled", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start={null} />);
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("box");
  const row = await screen.findByRole("button", { name: /Gift box/ });
  const rows = () => document.querySelector<HTMLElement>(".wb-results")!;
  rows().scrollTop = 120;
  fireEvent.scroll(rows());
  await user.click(row);
  await user.click(screen.getByRole("button", { name: "gallery" }));
  await screen.findByRole("button", { name: /Gift box/ });
  expect(rows().scrollTop).toBe(120);
});

it("counts what the tag filter leaves listed", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start={null} />);
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("box");
  await screen.findByRole("button", { name: /Gift box/ });
  const count = () => document.querySelector(".wb-search-count")!.textContent;
  expect(count()).toBe("2");
  await user.click(screen.getByRole("button", { name: "Filter by tag" }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "paper" }),
  );
  await waitFor(() => expect(count()).toBe("1"));
});

it("offers a move's undo and redo on both boards, as one step", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start={BOARD} />);
  await screen.findByText("Wrap the bowls");
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("bowls{Enter}");
  await user.click(screen.getByRole("button", { name: "More actions" }));
  await user.click(
    await screen.findByRole("menuitem", { name: "Move to board…" }),
  );
  await user.type(
    await screen.findByRole("combobox", { name: "Boards" }),
    "Launch",
  );
  await user.click(screen.getByRole("option", { name: "Create “Launch”" }));
  await user.click(await screen.findByRole("button", { name: "Open" }));
  await screen.findByRole("heading", { name: "Launch" });
  const button = (name: "Undo" | "Redo") =>
    within(
      screen.getByRole("toolbar", { name: "Canvas tools" }),
    ).getByRole<HTMLButtonElement>("button", { name });

  // Undone on the target, which the move made: back to where it came from.
  await waitFor(() => expect(button("Undo").disabled).toBe(false));
  await user.click(button("Undo"));
  await screen.findByRole("heading", { name: "Spring" });
  await waitFor(() => expect(button("Redo").disabled).toBe(false));
  expect(button("Undo").disabled).toBe(true);
  await user.click(button("Redo"));
  await waitFor(() => expect(button("Undo").disabled).toBe(false));
  expect(button("Redo").disabled).toBe(true);
  expect(sent("set_note_move")).toMatchObject([
    { undone: true },
    { undone: false },
  ]);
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
