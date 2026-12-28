// @vitest-environment jsdom
import { useState } from "react";
import {
  act,
  cleanup,
  createEvent,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { attachments } from "@/lib/api/attachments";
import { TooltipProvider } from "@/components/ui/tooltip";
import { renderWithReads } from "@/test/render-with-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { SCRATCHPAD_BOARD_ID, type Note } from "./api";
import { DraftRecoveryContext } from "@/lib/draft-recovery-context";
import { Whiteboards, type NoteTarget } from "./Whiteboards";
import { NOTE_CAPTURED } from "./api";
import { RESTORED_NOTES } from "@/features/chats/board-chat";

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

// The tag list scrolls its highlighted row into view.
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
let boardName: string;
let calls: [string, Record<string, unknown>][];
beforeEach(() => {
  notes = [note("n1", "Wrap the bowls", 84), note("n2", "Gift box", 348)];
  calls = [];
  boardName = "Spring collection";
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
        { id: "spring", name: boardName, created_at: "2026-01-02T00:00:00Z" },
      ];
    if (command === "list_board_previews")
      return [
        {
          board: {
            id: "spring",
            name: boardName,
            created_at: "2026-01-02T00:00:00Z",
          },
          count: 2,
          changed_at: "2026-01-02T00:00:00Z",
          left: 84,
          top: 64,
          width: 504,
          notes: [],
        },
      ];
    if (command === "create_board")
      return { id: "new", name: input["name"], created_at: "" };
    if (command === "rename_board") boardName = String(input["name"]);
    if (command === "change_notes" || command === "duplicate_notes") return [];
    if (command === "board_notes") return notes;
    if (command === "list_note_tags")
      return ["paper", "launch"].map((name) => ({
        name,
        color: "teal",
        grouped: false,
        used: true,
      }));
    if (command === "board_groups") return [{ id: "g1", name: "Cards" }];
    if (command === "tagged_notes")
      return notes
        .filter((item) =>
          (input["tags"] as string[]).every((tag) => item.tags?.includes(tag)),
        )
        .map((item) => ({
          note: item,
          board: "Scratchpad",
          changed_at: item.created_at,
        }));
    if (command === "tag_notes")
      return notes.filter((item) =>
        (input["ids"] as string[]).includes(item.id),
      );
    if (command === "add_note") {
      const { body } = input["note"] as { body: string };
      const added = note("n3", body, 612);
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
  expect(written("add_note")).toMatchObject([
    { note: { body: "Shelf tags\nby Friday" } },
  ]);
  expect((sheet as HTMLTextAreaElement).value).toBe("");

  // ⌘Z in the empty sheet takes the note back.
  await user.keyboard("{Meta>}z{/Meta}");
  await waitFor(() =>
    expect(written("set_note_withdrawn")).toMatchObject([
      // Only while it still says what was written here.
      { id: "n3", withdrawn: true, was: "Shelf tags\nby Friday" },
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
  await waitFor(() => expect(written("add_note")).toHaveLength(1));

  await waitFor(() => expect(add.disabled).toBe(true));
  await user.upload(
    container.querySelector<HTMLInputElement>('input[type="file"]')!,
    png("chosen.png"),
  );
  await waitFor(() => expect(add.disabled).toBe(false));
  await user.click(add);
  await waitFor(() =>
    expect(written("add_note")).toMatchObject([
      { note: { body: "![pasted.png](ticketd://attachment/pasted.png)" } },
      { note: { body: "![chosen.png](ticketd://attachment/chosen.png)" } },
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

const openSpring = async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await user.click(
    await screen.findByRole("button", {
      name: "Spring collection, 2 notes",
    }),
  );
  await screen.findByRole("toolbar", { name: "Canvas tools" });
  await card("Wrap the bowls");
  return user;
};

it("adds what is written in a named board's field to that board", async () => {
  const user = await openSpring();
  const field = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Add a note",
  });
  await user.type(field, "Price the set{Enter}");
  await card("Price the set");
  expect(written("add_note")).toMatchObject([
    {
      boardId: "spring",
      note: { body: "Price the set", place: { kind: "free", after: null } },
    },
  ]);
  expect(field.value).toBe("");
});

it("moves, widens and duplicates the selected notes by key", async () => {
  const user = await openSpring();
  (document.activeElement as HTMLElement).blur();
  await user.keyboard("{Meta>}a{/Meta}{Shift>}{ArrowRight}{/Shift}");
  await waitFor(() =>
    expect(written("change_notes")).toMatchObject([
      {
        changes: [
          { id: "n1", x: 116, y: 64 },
          { id: "n2", x: 380, y: 64 },
        ],
      },
    ]),
  );
  // Alt and an arrow stay Back and Forward.
  await user.keyboard("{Alt>}{ArrowLeft}{/Alt}");
  await user.keyboard("{Meta>}{ArrowRight}{/Meta}{Meta>}d{/Meta}");
  await waitFor(() =>
    expect(written("duplicate_notes")).toMatchObject([{ ids: ["n1", "n2"] }]),
  );
  expect(written("change_notes")[1]).toMatchObject({
    changes: [
      { id: "n1", width: 256 },
      { id: "n2", width: 256 },
    ],
  });
});

it("renames a board from its heading", async () => {
  const user = await openSpring();
  (document.activeElement as HTMLElement).blur();
  await user.keyboard("{F2}");
  const name = screen.getByRole("textbox", { name: "Board name" });
  await user.clear(name);
  await user.type(name, "Summer collection{Enter}");
  await screen.findByRole("heading", { name: "Summer collection" });
  expect(written("rename_board")).toMatchObject([
    { id: "spring", name: "Summer collection" },
  ]);
});

it("opens a new board ready to be named", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.click(screen.getByRole("button", { name: "New board" }));
  expect(
    (
      await screen.findByRole<HTMLInputElement>("textbox", {
        name: "Board name",
      })
    ).value,
  ).toBe("Untitled board");
});

it("places a note with N and saves it when writing ends", async () => {
  // The editor is a large lazy chunk; load it before the clock starts.
  await import("@/features/markdown/MarkdownEditor");
  const user = await openSpring();
  (document.activeElement as HTMLElement).blur();
  await user.keyboard("n");
  fireEvent.click(document.querySelector(".react-flow__pane")!, {
    clientX: 300,
    clientY: 200,
  });
  // The editor loads on first use.
  const writer = await screen.findByRole(
    "textbox",
    { name: /Note text in Markdown/ },
    { timeout: 20_000 },
  );
  await user.click(writer);
  await user.keyboard("{Escape}");
  // Left empty, it disappears.
  await waitFor(() =>
    expect(
      screen.queryByRole("textbox", { name: /Note text in Markdown/ }),
    ).toBeNull(),
  );
  expect(written("add_note")).toEqual([]);
}, 120_000);

it("keeps each board's own draft", async () => {
  const user = await openSpring();
  await user.type(
    screen.getByRole("textbox", { name: "Add a note" }),
    "For spring",
  );
  await user.click(screen.getByRole("button", { name: "Back to Whiteboards" }));
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Write a note" })
      .value,
  ).toBe("");
  await user.click(
    screen.getByRole("button", { name: "Spring collection, 2 notes" }),
  );
  expect(
    screen.getByRole<HTMLTextAreaElement>("textbox", { name: "Add a note" })
      .value,
  ).toBe("For spring");
});

const png = (name: string) => new File(["x"], name, { type: "image/png" });
const uploads = () => {
  vi.spyOn(attachments, "upload").mockImplementation(
    async (file) => ({ id: (file as File).name }) as never,
  );
  vi.spyOn(attachments, "uri").mockImplementation(
    async (id) => `ticketd://attachment/${id}`,
  );
};
const pane = () => document.querySelector(".react-flow__pane")!;
const nodeOf = (id: string) =>
  document.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`)!;
/** jsdom has no PointerEvent or DragEvent: a mouse event under their name. */
const mouse = (
  target: Element | Window,
  type: string,
  init: MouseEventInit = {},
  extra: object = {},
) => {
  const event = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    ...init,
  });
  for (const [key, value] of Object.entries({ view: window, ...extra }))
    Object.defineProperty(event, key, { value });
  fireEvent(target as Element, event);
};

it.each([
  [
    "the Note tool",
    async (user: ReturnType<typeof userEvent.setup>) => {
      await user.click(screen.getByRole("button", { name: "Note" }));
      fireEvent.click(pane(), { clientX: 300, clientY: 200 });
    },
    "translate(180px,178px)",
  ],
  [
    "a double-click",
    async () =>
      void fireEvent.doubleClick(pane(), { clientX: 300, clientY: 200 }),
    "translate(280px,178px)",
  ],
])("places a note with %s", async (_, place, at) => {
  const user = await openSpring();
  await place(user);
  await waitFor(() => expect(nodeOf("unsaved").style.transform).toBe(at));
});

it("turns pasted text and a pasted picture into notes", async () => {
  uploads();
  await openSpring();
  (document.activeElement as HTMLElement).blur();
  const paste = (files: File[], text: string) =>
    fireEvent.paste(document.body, {
      clipboardData: { files, getData: () => text },
    });
  paste([], " Pasted words ");
  await waitFor(() => expect(written("add_note")).toHaveLength(1));
  paste([png("pasted.png")], "");
  await waitFor(() =>
    expect(written("add_note")).toMatchObject([
      { note: { body: "Pasted words", place: { kind: "free" } } },
      { note: { body: "![pasted.png](ticketd://attachment/pasted.png)" } },
    ]),
  );
});

it("offers tags under # and adds one only when it is chosen", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  const sheet = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Write a note",
  });
  // Pasted hashtags stay text.
  await user.click(sheet);
  await user.paste("#pa");
  expect(screen.queryByRole("listbox", { name: "Tags" })).toBeNull();
  await user.clear(sheet);

  await user.type(sheet, "Kraft #pa");
  await screen.findByRole("option", { name: "paper" });
  // Escape keeps what was typed.
  await user.keyboard("{Escape}");
  expect(screen.queryByRole("listbox", { name: "Tags" })).toBeNull();
  expect(sheet.value).toBe("Kraft #pa");

  await user.type(sheet, " #lau");
  await screen.findByRole("option", { name: "launch" });
  await user.keyboard("{Enter}");
  expect(sheet.value).toBe("Kraft #pa");
  expect(written("add_note")).toEqual([]);
  screen.getByRole("button", { name: "Remove tag launch" });
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(written("add_note")).toMatchObject([
      { note: { body: "Kraft #pa", tags: ["launch"] } },
    ]),
  );
});

it("closes the # list when the caret leaves the word, and removes nothing", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  const sheet = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Write a note",
  });
  const list = () => screen.queryByRole("listbox", { name: "Tags" });

  await user.type(sheet, "Kraft #pa");
  await screen.findByRole("option", { name: "paper" });
  await user.keyboard("{ArrowLeft}");
  expect(list()).toBeNull();

  await user.type(sheet, "{End} #pa");
  await screen.findByRole("option", { name: "paper" });
  sheet.setSelectionRange(0, 0);
  fireEvent.pointerUp(sheet);
  expect(list()).toBeNull();

  // The caret moved and nothing said so before the choice.
  await user.type(sheet, "{End} #pa");
  await screen.findByRole("option", { name: "paper" });
  sheet.setSelectionRange(0, 0);
  fireEvent.keyDown(sheet, { key: "Enter" });
  expect(sheet.value).toBe("Kraft #pa #pa #pa");
  expect(screen.queryByRole("button", { name: "Remove tag paper" })).toBeNull();
});

it("offers tags under # in the board's field", async () => {
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.click(screen.getByRole("button", { name: "Open Scratchpad" }));
  const field = await screen.findByRole<HTMLTextAreaElement>("textbox", {
    name: "Add a note",
  });
  await user.type(field, "Kraft #lau");
  await screen.findByRole("option", { name: "launch" });
  await user.keyboard("{Enter}");
  expect(field.value).toBe("Kraft");
  screen.getByRole("button", { name: "Remove tag launch" });
  await user.keyboard("{Enter}");
  await waitFor(() =>
    expect(written("add_note")).toMatchObject([
      { note: { body: "Kraft", tags: ["launch"] } },
    ]),
  );
});

it("creates a tag from the picker", async () => {
  const user = await openSpring();
  (document.activeElement as HTMLElement).blur();
  await user.keyboard("{Meta>}a{/Meta}t");
  await screen.findByRole("option", { name: "paper" });
  await user.keyboard("Gold");
  await user.click(await screen.findByRole("option", { name: /gold/i }));
  await waitFor(() =>
    expect(written("tag_notes")).toMatchObject([
      { ids: ["n1", "n2"], tag: "gold", present: true },
    ]),
  );
});

it("puts a dropped picture where it was dropped", async () => {
  uploads();
  await openSpring();
  mouse(
    pane(),
    "drop",
    { clientX: 300, clientY: 200 },
    { dataTransfer: { files: [png("dropped.png")], types: ["Files"] } },
  );
  await waitFor(() =>
    expect(written("add_note")).toMatchObject([
      {
        note: {
          body: "![dropped.png](ticketd://attachment/dropped.png)",
          place: { kind: "at", x: 300, y: 200 },
        },
      },
    ]),
  );
});

it("tags several notes at once, with a dash for a tag on only some", async () => {
  notes = [{ ...notes[0]!, tags: ["paper"] }, notes[1]!];
  const user = await openSpring();
  (document.activeElement as HTMLElement).blur();
  await user.keyboard("{Meta>}a{/Meta}t");
  const paper = await screen.findByRole("option", { name: "paper" });
  expect(paper.getAttribute("aria-checked")).toBe("mixed");
  await user.click(paper);
  await waitFor(() =>
    expect(written("tag_notes")).toMatchObject([
      { ids: ["n1", "n2"], tag: "paper", present: true },
    ]),
  );
  // Undo takes the tag back off the notes that got it.
  await user.keyboard("{Escape}{Meta>}z{/Meta}");
  await waitFor(() =>
    expect(written("tag_notes")[1]).toMatchObject({
      tag: "paper",
      present: false,
    }),
  );
});

it("moves a note by dragging it", async () => {
  await openSpring();
  mouse(nodeOf("n1"), "mousedown", { clientX: 100, clientY: 100 });
  // The canvas counts a drag from the first move past its threshold.
  mouse(window, "mousemove", { clientX: 150, clientY: 120 });
  mouse(window, "mousemove", { clientX: 200, clientY: 150 });
  mouse(window, "mouseup", { clientX: 200, clientY: 150 });
  await waitFor(() =>
    expect(written("change_notes")).toMatchObject([
      { changes: [{ id: "n1", x: 134, y: 94 }] },
    ]),
  );
});

it("sets a note's width by dragging its grip, between 160 and 560", async () => {
  await openSpring();
  fireEvent.click(await card("Wrap the bowls"));
  const drag = (to: number) => {
    mouse(document.querySelector(".wb-grip")!, "pointerdown", { clientX: 300 });
    mouse(window, "pointermove", { clientX: to });
    mouse(window, "pointerup", { clientX: to });
  };
  drag(400);
  await waitFor(() => expect(written("change_notes")).toHaveLength(1));
  drag(2000);
  await waitFor(() =>
    expect(written("change_notes")).toMatchObject([
      { changes: [{ id: "n1", width: 340 }] },
      { changes: [{ id: "n1", width: 560 }] },
    ]),
  );
});

it("copies a note as Markdown from its menu", async () => {
  notes = [note("n1", "**Wrap** the bowls", 84)];
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await user.click(
    await screen.findByRole("button", {
      name: "Spring collection, 2 notes",
    }),
  );
  await screen.findByRole("toolbar", { name: "Canvas tools" });
  fireEvent.contextMenu(await card("Wrap"));
  await user.click(
    await screen.findByRole("menuitem", { name: "Copy as Markdown" }),
  );
  await waitFor(async () =>
    expect(await navigator.clipboard.readText()).toBe("**Wrap** the bowls"),
  );
});

it("fades what a board's filter leaves out, and selects the matches when asked", async () => {
  notes = [
    { ...notes[0]!, tags: ["paper"] },
    { ...notes[1]!, group: "g1" },
  ];
  const user = await openSpring();
  const group = () => document.querySelector<HTMLElement>(".wb-group")!;
  await user.click(screen.getByRole("button", { name: "Filter by tag" }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "paper" }),
  );
  await user.keyboard("{Escape}");
  const other = await card("Gift box");
  expect(other.dataset["dimmed"]).toBe("true");
  // A group with no match fades too.
  expect(group().dataset["dimmed"]).toBe("true");
  expect((await card("Wrap the bowls")).dataset["dimmed"]).toBeUndefined();
  expect(screen.queryByRole("toolbar", { name: "Selected notes" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "Select 1" }));
  expect((await card("Wrap the bowls")).ariaCurrent).toBe("true");
  await user.click(screen.getByRole("button", { name: "Clear filters" }));
  expect((await card("Gift box")).dataset["dimmed"]).toBeUndefined();
  expect(group().dataset["dimmed"]).toBeUndefined();
});

it("lists the matching notes of every board in the filtered gallery", async () => {
  notes = [{ ...notes[0]!, tags: ["paper"] }, notes[1]!];
  const user = userEvent.setup();
  renderWithReads(<Page />);
  await card("Wrap the bowls");
  await user.click(screen.getByRole("button", { name: "Filter by tag" }));
  await user.click(
    await screen.findByRole("menuitemcheckbox", { name: "paper" }),
  );
  await user.keyboard("{Escape}");
  const row = await screen.findByRole("button", { name: /Wrap the bowls/ });
  expect(row.textContent).toContain("Scratchpad");
  expect(screen.queryByText("Gift box")).toBeNull();
});

it("shows a command line's changes without moving the canvas or the note being written", async () => {
  await import("@/features/markdown/MarkdownEditor");
  const user = userEvent.setup();
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <Page />
    </TestReads>,
  );
  await user.click(
    await screen.findByRole("button", { name: "Spring collection, 2 notes" }),
  );
  await card("Wrap the bowls");
  await user.keyboard("n");
  fireEvent.click(document.querySelector(".react-flow__pane")!, {
    clientX: 300,
    clientY: 200,
  });
  const writer = await screen.findByRole(
    "textbox",
    { name: /Note text in Markdown/ },
    { timeout: 20_000 },
  );
  await user.type(writer, "Half a thought");
  const viewport = () =>
    document.querySelector<HTMLElement>(".react-flow__viewport")!.style
      .transform;
  const before = viewport();

  notes = [
    { ...notes[0]!, body: "Wrap the cups" },
    notes[1]!,
    // Far outside the view: the canvas must not go after it.
    { ...note("a1", "From the agent", 5000), author: "claude-code" },
  ];
  await act(async () => signal.change());

  await card("Wrap the cups");
  expect(viewport()).toBe(before);
  expect(writer.textContent).toContain("Half a thought");
  expect(document.body.contains(writer)).toBe(true);
}, 120_000);

it("undoes only the person's own steps: an agent's notes stay", async () => {
  const user = userEvent.setup();
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <Page />
    </TestReads>,
  );
  await card("Wrap the bowls");
  await user.keyboard("a");
  await user.keyboard("Mine{Enter}");
  await card("Mine");
  notes = [...notes, { ...note("a1", "From the agent", 876), author: "codex" }];
  await act(async () => signal.change());
  await card("From the agent");

  await user.keyboard("{Meta>}z{/Meta}{Meta>}z{/Meta}");
  await waitFor(() =>
    expect(written("set_note_withdrawn")).toMatchObject([{ id: "n3" }]),
  );
  expect(written("set_note_withdrawn")).toHaveLength(1);
  expect(written("set_notes_trashed")).toEqual([]);
  expect(written("change_notes")).toEqual([]);
});

const viewportOf = () =>
  document.querySelector<HTMLElement>(".react-flow__viewport")!.style.transform;

it("brings the person's own Quick Capture into view on Scratchpad", async () => {
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <TooltipProvider>
        <Whiteboards board={SCRATCHPAD_BOARD_ID} onBoard={() => {}} active />
      </TooltipProvider>
    </TestReads>,
  );
  await card("Wrap the bowls");
  const before = viewportOf();
  act(() => {
    window.dispatchEvent(new CustomEvent(NOTE_CAPTURED, { detail: "q1" }));
  });
  notes = [...notes, note("q1", "Captured outside", 5000)];
  await act(async () => signal.change());

  await card("Captured outside");
  expect(viewportOf()).not.toBe(before);
});

it("keeps the writer's focus after every button beside it", async () => {
  vi.spyOn(attachments, "upload").mockImplementation(
    async () => ({ id: "a1" }) as never,
  );
  vi.spyOn(attachments, "uri").mockResolvedValue("ticketd://attachment/a1");
  const user = userEvent.setup();
  const { container } = renderWithReads(<Page />);
  await card("Wrap the bowls");
  const sheet = screen.getByRole("textbox", { name: "Write a note" });
  const focused = () => expect(document.activeElement).toBe(sheet);

  await user.type(sheet, "Shelf tags");
  await user.click(screen.getByRole("button", { name: /^Add/ }));
  focused();
  await user.upload(
    container.querySelector<HTMLInputElement>('input[type="file"]')!,
    new File(["x"], "tide.png", { type: "image/png" }),
  );
  await screen.findByRole("button", { name: "Remove picture" });
  await waitFor(focused);
  await user.click(screen.getByRole("button", { name: "Remove picture" }));
  focused();
  await user.type(sheet, "#pap");
  await user.keyboard("{Enter}");
  await user.click(screen.getByRole("button", { name: "Remove tag paper" }));
  focused();
});

it("keeps a placed note selected and focused once it is written", async () => {
  await import("@/features/markdown/MarkdownEditor");
  const signal = fakeChangeSignal();
  render(
    <TestReads signal={signal}>
      <Page />
    </TestReads>,
  );
  const user = userEvent.setup();
  await user.click(
    await screen.findByRole("button", { name: "Spring collection, 2 notes" }),
  );
  await card("Wrap the bowls");
  await user.keyboard("n");
  fireEvent.click(document.querySelector(".react-flow__pane")!, {
    clientX: 300,
    clientY: 200,
  });
  const writer = await screen.findByRole(
    "textbox",
    { name: /Note text in Markdown/ },
    { timeout: 20_000 },
  );
  // jsdom has no contenteditable support, so the editor sees neither typing
  // nor a caret: give it both, then paste.
  Object.defineProperty(HTMLElement.prototype, "isContentEditable", {
    configurable: true,
    get(this: HTMLElement) {
      return this.closest('[contenteditable="true"]') !== null;
    },
  });
  writer.focus();
  window.getSelection()!.collapse(writer.querySelector("[data-slate-node]"), 0);
  fireEvent(document, new Event("selectionchange"));
  await act(() => new Promise((resolve) => setTimeout(resolve, 150)));
  const paste = createEvent.paste(writer);
  Object.defineProperty(paste, "clipboardData", {
    value: { getData: () => "Placed", files: [], types: ["text/plain"] },
  });
  fireEvent(writer, paste);
  await user.keyboard("{Escape}");
  await act(async () => signal.change());

  const made = await card("Placed");
  await waitFor(() => expect(made.ariaCurrent).toBe("true"));
  await waitFor(() =>
    expect(document.activeElement?.getAttribute("data-note")).toBe("n3"),
  );
}, 120_000);

it("does nothing while another page is on screen", async () => {
  renderWithReads(
    <TooltipProvider>
      <Whiteboards board="spring" onBoard={() => {}} active={false} />
    </TooltipProvider>,
  );
  await card("Wrap the bowls");
  const restore = new CustomEvent(RESTORED_NOTES, {
    cancelable: true,
    detail: { boardId: "spring", step: null, message: "Restored the note" },
  });
  act(() => {
    window.dispatchEvent(restore);
  });
  // The Chat that asked says so itself.
  expect(restore.defaultPrevented).toBe(false);
  expect(screen.queryByText("Restored the note")).toBeNull();
});
