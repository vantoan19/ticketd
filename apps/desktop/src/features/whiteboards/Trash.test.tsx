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
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { renderWithReads } from "@/test/render-with-reads";
import type { Note, Trashed } from "./api";
import { Whiteboards } from "./Whiteboards";

const spring = {
  id: "spring",
  name: "Spring collection",
  created_at: "2026-01-02T00:00:00Z",
};
const note = (id: string, body: string, x: number): Note => ({
  id,
  board_id: "spring",
  body,
  x,
  y: 64,
  width: 240,
  color: null,
  created_at: "2026-01-01T00:00:00Z",
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  clearMocks();
  localStorage.clear();
});

Element.prototype.scrollIntoView = () => {};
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
let trashedNotes: Set<string>;
let boardTrashed: boolean;
let calls: [string, Record<string, unknown>][];
/** Holds back the read of Trash. */
let trashSlow: boolean;
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 84), note("n2", "**Gift** box", 348)];
  trashedNotes = new Set();
  boardTrashed = false;
  calls = [];
  trashSlow = false;
  mockWindows("main");
  mockIPC(
    (command, args) => {
      const input = (args ?? {}) as Record<string, unknown>;
      calls.push([command, input]);
      const live = notes.filter((item) => !trashedNotes.has(item.id));
      switch (command) {
        case "list_boards":
          return boardTrashed ? [] : [spring];
        case "list_board_previews":
          return boardTrashed
            ? []
            : [
                {
                  board: spring,
                  count: live.length,
                  changed_at: spring.created_at,
                  left: 84,
                  top: 64,
                  width: 504,
                  notes: [],
                },
              ];
        case "list_note_tags":
          return [{ name: "paper", color: "teal", grouped: false, used: true }];
        case "board_notes":
          return input["boardId"] === "spring" ? live : [];
        case "whiteboard_trash": {
          if (trashSlow) return new Promise(() => {});
          const at = new Date().toISOString();
          const rows: Trashed[] = boardTrashed
            ? [
                {
                  board: spring,
                  note: null,
                  count: live.length,
                  trashed_at: at,
                },
              ]
            : notes
                .filter((item) => trashedNotes.has(item.id))
                .map((item) => ({
                  board: spring,
                  note: item,
                  count: 0,
                  trashed_at: at,
                }));
          return rows;
        }
        case "set_notes_trashed":
          for (const id of input["ids"] as string[])
            if (input["trashed"]) trashedNotes.add(id);
            else trashedNotes.delete(id);
          return null;
        case "set_board_trashed":
          boardTrashed = input["trashed"] as boolean;
          return null;
        case "change_notes":
          notes = notes.map((item) => ({
            ...item,
            ...(input["changes"] as Note[]).find(
              (change) => change.id === item.id,
            ),
          }));
          return notes;
        case "terminal_running_for_owner":
          return [];
        default:
          return null;
      }
    },
    { shouldMockEvents: true },
  );
});

function Page({ start = null }: { start?: string | null }) {
  const [board, setBoard] = useState<string | null>(start);
  return (
    <TooltipProvider>
      <MainObjectTabsProvider>
        <Whiteboards board={board} onBoard={setBoard} active />
      </MainObjectTabsProvider>
    </TooltipProvider>
  );
}
const written = (command: string) =>
  calls.filter(([name]) => name === command).map(([, input]) => input);

it("moves the selected notes to Trash with the key, and Undo brings them back", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start="spring" />);
  await screen.findByText("Wrap the bowls");
  await user.keyboard("{Meta>}a{/Meta}{Backspace}");
  await screen.findByText("Moved 2 notes to Trash");
  await waitFor(() => expect(screen.queryByText("Wrap the bowls")).toBeNull());
  const line = document.querySelector<HTMLElement>("[data-slot=status-line]")!;
  await user.click(within(line).getByRole("button", { name: "Undo" }));
  await screen.findByText("Wrap the bowls");
  expect(written("set_notes_trashed")).toMatchObject([
    { ids: ["n1", "n2"], trashed: true },
    { ids: ["n1", "n2"], trashed: false },
  ]);
});

it("moves a board to Trash from its card, stopping its sessions", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await user.click(
    await screen.findByRole("button", { name: "Spring collection actions" }),
  );
  await user.click(screen.getByRole("menuitem", { name: "Move to Trash" }));
  await screen.findByText("Moved Spring collection to Trash");
  expect(written("set_board_trashed")).toMatchObject([
    { id: "spring", trashed: true },
  ]);
  expect(written("browser_close_owner_tabs")).toMatchObject([
    { owner: { kind: "board", id: "spring" } },
  ]);
  await user.keyboard("{Meta>}z{/Meta}");
  await screen.findByRole("button", { name: "Spring collection actions" });
});

it("lists its own Trash and restores a note to its board", async () => {
  trashedNotes.add("n2");
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await user.click(await screen.findByRole("button", { name: "More" }));
  await user.click(screen.getByRole("menuitem", { name: /^Trash\s*1$/ }));
  await screen.findByText("Gift box");
  await user.click(screen.getByRole("button", { name: "Restore this note" }));
  await screen.findByText("Restored the note to Spring collection");
  await screen.findByText("Trash is empty");
  await user.click(screen.getByRole("button", { name: "Open" }));
  await screen.findByRole("heading", { name: "Spring collection" });
});

it("opens a board in Trash read-only and restores it in place", async () => {
  boardTrashed = true;
  notes = [{ ...notes[0]!, tags: ["paper"] }, ...notes.slice(1)];
  const user = userEvent.setup();
  renderWithReads(<Page start="trash" />);
  await user.click(
    await screen.findByRole("button", { name: /^Spring collection/ }),
  );
  await screen.findByText("In Trash. Its 2 notes are kept.");
  await screen.findByText("Wrap the bowls");
  expect(screen.queryByRole("toolbar", { name: "Canvas tools" })).toBeNull();
  expect(screen.queryByRole("textbox")).toBeNull();
  await user.keyboard("{Meta>}a{/Meta}{Backspace}");
  expect(written("set_notes_trashed")).toEqual([]);

  // The keys that only move the view still work.
  const view = () =>
    document.querySelector<HTMLElement>(".react-flow__viewport")!.style
      .transform;
  for (const keys of ["{ArrowRight}", "+", "-", "0"]) {
    const before = view();
    await user.keyboard(keys);
    await waitFor(() => expect(view()).not.toBe(before));
  }

  // It can still be filtered by tag.
  await user.click(screen.getByRole("button", { name: "Filter by tag" }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "paper" }),
  );
  await user.keyboard("{Escape}");
  screen.getByRole("button", { name: "Select 1" });
  await user.click(screen.getByRole("button", { name: "Clear filters" }));

  // And searched: ⌘F marks the chosen note.
  await user.keyboard("{Meta>}f{/Meta}");
  await user.keyboard("bowls{Enter}");
  await waitFor(() =>
    expect(document.querySelector("mark")?.textContent).toBe("bowls"),
  );

  await user.click(screen.getByRole("button", { name: "Restore" }));
  await screen.findByText("Restored Spring collection");
  await screen.findByRole("toolbar", { name: "Canvas tools" });
  expect(screen.queryByRole("button", { name: "Open" })).toBeNull();
});

const undoInMessage = (user: ReturnType<typeof userEvent.setup>) =>
  user.click(
    within(
      document.querySelector<HTMLElement>("[data-slot=status-line]")!,
    ).getByRole("button", { name: "Undo" }),
  );

it("takes a board back out of Trash from the message of its own menu", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start="spring" />);
  await screen.findByText("Wrap the bowls");
  await user.click(screen.getByRole("button", { name: "Board actions" }));
  await user.click(screen.getByRole("menuitem", { name: "Move to Trash" }));
  await screen.findByText("Moved Spring collection to Trash");
  await undoInMessage(user);
  await screen.findByRole("button", { name: "Spring collection actions" });
  expect(written("set_board_trashed")).toMatchObject([
    { trashed: true },
    { id: "spring", trashed: false },
  ]);
});

it("undoes from the message the step it announced, not a later one", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page start="spring" />);
  fireEvent.contextMenu(await screen.findByText("Wrap the bowls"));
  await user.click(screen.getByRole("menuitem", { name: "Move to Trash" }));
  await screen.findByText("Moved the note to Trash");
  await waitFor(() => expect(screen.queryByText("Wrap the bowls")).toBeNull());
  await user.keyboard("{Meta>}a{/Meta}{ArrowRight}");
  await waitFor(() => expect(written("change_notes")).toHaveLength(1));
  await undoInMessage(user);
  await screen.findByText("Wrap the bowls");
  expect(written("set_notes_trashed")).toMatchObject([
    { trashed: true },
    { ids: ["n1"], trashed: false },
  ]);
  expect(written("change_notes")).toHaveLength(1);
});

it("draws nothing to edit until Trash is known", async () => {
  trashSlow = true;
  renderWithReads(<Page start="spring" />);
  await waitFor(() => expect(written("whiteboard_trash")).toHaveLength(1));
  expect(screen.queryByRole("toolbar", { name: "Canvas tools" })).toBeNull();
});
