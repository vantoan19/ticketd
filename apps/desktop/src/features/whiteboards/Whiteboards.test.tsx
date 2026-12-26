// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { attachments } from "@/lib/api/attachments";
import { TooltipProvider } from "@/components/ui/tooltip";
import { renderWithReads } from "@/test/render-with-reads";
import { SCRATCHPAD_BOARD_ID, type Note } from "./api";
import { DraftRecoveryContext } from "@/lib/draft-recovery-context";
import { Whiteboards, type NoteTarget } from "./Whiteboards";

const note = (id: string, body: string, x: number): Note => ({
  id,
  board_id: SCRATCHPAD_BOARD_ID,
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
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 84), note("n2", "Gift box", 348)];
  calls = [];
  mockIPC((command, args) => {
    const input = (args ?? {}) as Record<string, unknown>;
    calls.push([command, input]);
    if (command === "list_boards")
      return [
        {
          id: SCRATCHPAD_BOARD_ID,
          name: "Scratchpad",
          created_at: "2026-01-01T00:00:00Z",
        },
      ];
    if (command === "board_notes") return notes;
    if (command === "create_note") {
      const added = note("n3", String(input["body"]), 612);
      notes = [...notes, added];
      return added;
    }
    return null;
  });
});

function Page({ target }: { target?: NoteTarget }) {
  const [board, setBoard] = useState<string | null>(null);
  return (
    <TooltipProvider>
      <Whiteboards board={board} onBoard={setBoard} active target={target} />
    </TooltipProvider>
  );
}
const written = (command: string) =>
  calls.filter(([name]) => name === command).map(([, input]) => input);
const card = (name: string) =>
  screen.findByText(name).then((text) => text.closest("article")!);

it("puts what is written on the sheet on the desk with Enter", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.keyboard("a");
  const sheet = screen.getByRole("textbox", { name: "Write a note" });
  expect(document.activeElement).toBe(sheet);
  await user.keyboard("Shelf tags{Shift>}{Enter}{/Shift}by Friday{Enter}");
  await card("by Friday");
  expect(written("create_note")).toMatchObject([
    { body: "Shelf tags\nby Friday" },
  ]);
  expect((sheet as HTMLTextAreaElement).value).toBe("");

  // ⌘Z in the empty sheet takes the note back.
  await user.keyboard("{Meta>}z{/Meta}");
  await waitFor(() =>
    expect(written("set_note_withdrawn")).toMatchObject([
      { id: "n3", withdrawn: true },
    ]),
  );
});

it("puts a pasted or chosen picture on the note", async () => {
  vi.spyOn(attachments, "upload").mockImplementation(
    async (file) => ({ id: (file as File).name }) as never,
  );
  vi.spyOn(attachments, "uri").mockImplementation(
    async (id) => `ticketd://attachment/${id}`,
  );
  const user = userEvent.setup();
  const { container } = renderWithReads(<Page />);
  await card("Wrap the bowls");
  const add = screen.getByRole<HTMLButtonElement>("button", { name: /^Add/ });
  const png = (name: string) => new File(["x"], name, { type: "image/png" });

  fireEvent.paste(screen.getByRole("textbox", { name: "Write a note" }), {
    clipboardData: { files: [png("pasted.png")] },
  });
  await waitFor(() => expect(add.disabled).toBe(false));
  await user.click(add);
  await waitFor(() => expect(written("create_note")).toHaveLength(1));

  await waitFor(() => expect(add.disabled).toBe(true));
  await user.upload(
    container.querySelector<HTMLInputElement>('input[type="file"]')!,
    png("chosen.png"),
  );
  await waitFor(() => expect(add.disabled).toBe(false));
  await user.click(add);
  await waitFor(() =>
    expect(written("create_note")).toMatchObject([
      { body: "![pasted.png](ticketd://attachment/pasted.png)" },
      { body: "![chosen.png](ticketd://attachment/chosen.png)" },
    ]),
  );
});

it("opens Scratchpad with the sheet's draft in its field, and goes back", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.type(
    screen.getByRole("textbox", { name: "Write a note" }),
    "Half a thought",
  );
  await user.click(screen.getByRole("button", { name: "Open Scratchpad" }));
  expect(
    await screen.findByDisplayValue("Half a thought", undefined, {}),
  ).toBeTruthy();
  await screen.findByRole("textbox", { name: "Add a note" });
  await user.click(screen.getByRole("button", { name: "Back to Whiteboards" }));
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Write a note" })
      .value,
  ).toBe("Half a thought");
});

it("opens the board at the note clicked on the card", async () => {
  renderWithReads(<Page />);
  fireEvent.click(await card("Gift box"));
  await screen.findByRole("toolbar", { name: "Canvas tools" });
  await waitFor(async () =>
    expect((await card("Gift box")).ariaCurrent).toBe("true"),
  );
  expect((await card("Wrap the bowls")).ariaCurrent).toBeFalsy();
});

it("selects notes from the keyboard on the open board", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.click(screen.getByRole("button", { name: "Open Scratchpad" }));
  await screen.findByRole("toolbar", { name: "Canvas tools" });
  (document.activeElement as HTMLElement).blur();
  await user.tab();
  await user.keyboard(" ");
  expect((await card("Wrap the bowls")).getAttribute("aria-current")).toBe(
    "true",
  );
  await user.tab();
  await user.keyboard(" ");
  await waitFor(async () =>
    expect((await card("Gift box")).getAttribute("aria-current")).toBe("true"),
  );
  expect(
    screen.getByRole("toolbar", { name: "Selected notes" }).textContent,
  ).toContain("Add 2 to chat");
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("toolbar", { name: "Selected notes" })).toBeNull();
});

it("offers only Open and Copy link for Scratchpad", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.click(
    screen.getByRole("button", { name: "Scratchpad actions", hidden: true }),
  );
  expect(
    screen.getAllByRole("menuitem").map((item) => item.textContent),
  ).toEqual(["Open", "Copy link"]);
});

it("shows a note asked for from elsewhere as selected", async () => {
  renderWithReads(<Page target={{ noteId: "n2", key: 1 }} />);
  await waitFor(async () =>
    expect((await card("Gift box")).getAttribute("aria-current")).toBe("true"),
  );
});

it("keeps the unsent draft when the page is left and opened again", async () => {
  const user = userEvent.setup();
  const stored = new Map<string, unknown>();
  const recovery = {
    active: true,
    retry: () => {},
    read: <T,>(owner: string) => (stored.get(owner) as T) ?? null,
    put: async (owner: string, payload: unknown) => {
      stored.set(owner, payload);
    },
    flush: async () => {},
    reloadAfterRestore: async () => {},
  };
  const open = () =>
    renderWithReads(
      <DraftRecoveryContext value={recovery}>
        <Page />
      </DraftRecoveryContext>,
    );
  const first = open();
  await user.type(
    screen.getByRole("textbox", { name: "Write a note" }),
    "Half a thought",
  );
  first.unmount();
  open();
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Write a note" })
      .value,
  ).toBe("Half a thought");
});

it("draws only the notes in sight among 500", async () => {
  notes = Array.from({ length: 500 }, (_, index) => ({
    ...note(`m${index}`, `Thought ${index}`, 84),
    y: 64 + index * 112,
  }));
  renderWithReads(<Page />);
  await card("Thought 0");
  expect(document.querySelectorAll("article").length).toBeLessThan(20);
});
