// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { setNewTicketHandler } from "@/features/tickets/new-ticket-request";
import { renderWithReads } from "@/test/render-with-reads";
import { SCRATCHPAD_BOARD_ID } from "./api";
import { fromNote } from "./note-links";
import { Whiteboards } from "./Whiteboards";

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
Element.prototype.scrollIntoView = () => {};
Element.prototype.hasPointerCapture = () => false;

const note = (id: string, body: string, x: number) => ({
  id,
  board_id: SCRATCHPAD_BOARD_ID,
  body,
  x,
  y: 64,
  width: 240,
  color: null,
  created_at: "2026-01-01T00:00:00Z",
});

let calls: [string, Record<string, unknown>][];
const written = (command: string) =>
  calls.filter(([name]) => name === command).map(([, input]) => input);

beforeEach(() => {
  calls = [];
  mockIPC((command, args) => {
    const input = (args ?? {}) as Record<string, unknown>;
    calls.push([command, input]);
    if (command === "list_boards")
      return [{ id: SCRATCHPAD_BOARD_ID, name: "Scratchpad", created_at: "" }];
    if (command === "board_notes")
      return [
        note("n1", "## Photos\n- Paper close-ups", 84),
        note("n2", "Gift box", 348),
      ];
    if (command === "board_note_links")
      return [
        {
          note_id: "n2",
          kind: "ticket",
          record_id: "t1",
          label: "T-CK64",
          title: "Gift box",
          status: "Todo",
          project_status: { id: "idea", name: "Idea", color: "teal" },
          trashed: true,
        },
      ];
    if (command === "save_document")
      return {
        id: "d1",
        title: input["title"],
        summary: null,
        heading: input["title"],
        body: input["body"],
        created_at: "",
        updated_at: "1",
        trashed: false,
      };
    if (command === "draft_retentions") return [];
    if (command === "draft_cutover_pending") return false;
    if (command === "workspace_id") return "w";
    return null;
  });
});
afterEach(() => {
  cleanup();
  localStorage.clear();
  setNewTicketHandler(null);
  clearMocks();
});

function Page() {
  const [board, setBoard] = useState<string | null>(SCRATCHPAD_BOARD_ID);
  return (
    <TooltipProvider>
      <Whiteboards board={board} onBoard={setBoard} active />
    </TooltipProvider>
  );
}

const menuOf = async (user: ReturnType<typeof userEvent.setup>, text: string) =>
  user.pointer({
    keys: "[MouseRight]",
    target: await screen.findByText(text),
  });

it("takes the title from a note's first line and keeps the rest", () => {
  expect(
    fromNote(
      "![a](ticketd://attachment/w/a)\n\n**Sample** pack\nThree papers.",
    ),
  ).toEqual({
    title: "Sample pack",
    body: "![a](ticketd://attachment/w/a)\n\nThree papers.",
  });
  const recording = "[recording-1.mp4](ticketd://attachment/w/b)";
  expect(fromNote(`${recording}\nSlow save`)).toEqual({
    title: "Slow save",
    body: recording,
  });
  const long = "x".repeat(1200);
  expect(fromNote(long)).toEqual({ title: "x".repeat(1000), body: long });
});

it("fills the usual New ticket window from a note, naming its board", async () => {
  const user = userEvent.setup();
  const handler = vi.fn();
  setNewTicketHandler(handler);
  renderWithReads(<Page />);
  await menuOf(user, "Photos");
  await user.click(
    await screen.findByRole("menuitem", { name: "Create ticket…" }),
  );
  expect(handler).toHaveBeenCalledWith(
    expect.objectContaining({
      title: "Photos",
      body: "- Paper close-ups\n\nFrom Scratchpad",
      note: "n1",
    }),
  );
  expect(written("set_note_link")).toEqual([]);
});

it("starts a Document from a note, saves it and links the note", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await menuOf(user, "Photos");
  await user.click(
    await screen.findByRole("menuitem", { name: "Create Document…" }),
  );
  await waitFor(() =>
    expect(written("set_note_link")).toEqual([
      expect.objectContaining({ noteId: "n1", record: "d1", linked: true }),
    ]),
  );
  expect(written("save_document")[0]).toMatchObject({
    title: "Photos",
    body: "- Paper close-ups",
  });
});

it("shows a trashed ticket on its note, in its Project's status color", async () => {
  renderWithReads(<Page />);
  const link = await screen.findByText("T-CK64 · In Trash");
  expect(link.parentElement!.querySelector("[data-color=teal]")).toBeTruthy();
});

it("does not offer linked work for several notes", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await screen.findByText("Gift box");
  await user.keyboard("{Control>}a{/Control}");
  await menuOf(user, "Gift box");
  await screen.findByRole("menuitem", { name: /Duplicate/ });
  expect(screen.queryByRole("menuitem", { name: "Create ticket…" })).toBeNull();
  expect(
    screen.queryByRole("menuitem", { name: "Create Document…" }),
  ).toBeNull();
});

it("reaches a note's chips with Tab, on the way through the notes", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await screen.findByText(/T-CK64/);
  const on = () => document.activeElement!;
  await user.tab();
  while (!on().textContent?.startsWith("Gift box")) await user.tab();
  const card = on();
  await user.tab();
  expect(on().tagName).toBe("BUTTON");
  expect(on().textContent).toContain("T-CK64");
  await user.keyboard(" ");
  expect(card.getAttribute("aria-selected")).not.toBe("true");
  await user.tab({ shift: true });
  expect(on()).toBe(card);
});
