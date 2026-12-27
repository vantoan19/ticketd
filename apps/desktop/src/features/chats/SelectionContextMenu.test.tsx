// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { createMockChatClient } from "@/features/chats/mock-client";
import {
  NEW_CHAT,
  chatSource,
  clearQuotes,
  useQuotes,
} from "@/features/chats/quotes";
import { chordLabel, shortcutLabel } from "@/lib/shortcuts";
import { setNewTicketHandler } from "@/features/tickets/new-ticket-request";
import { useContextMenuGuard } from "@/app/use-context-menu-guard";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const written = vi.hoisted(() => ({ text: [] as string[] }));
vi.mock("@/lib/clipboard", () => ({
  writeClipboard: async (text: string) => {
    written.text.push(text);
    return null;
  },
}));

afterEach(() => {
  cleanup();
  clearQuotes(NEW_CHAT);
  setNewTicketHandler(null);
  written.text = [];
});

function Quotes() {
  const { quotes } = useQuotes(NEW_CHAT);
  return (
    <output aria-label="Quotes">
      {quotes.map((quote) => `${quote.source}: ${quote.text}`).join("|")}
    </output>
  );
}

/** The shell's right-click guard, which routes selected prose to the menu. */
function Guard() {
  useContextMenuGuard();
  return null;
}

function setup(update?: { author: string; at: string }) {
  render(
    <ChatClientContext value={createMockChatClient({ chats: [] })}>
      <ChatProvider>
        <Guard />
        <div
          {...chatSource(
            "T-KQ12 · Description",
            { kind: "ticket", id: "t1" },
            {
              link: "[T-KQ12](ticketd://ticket/T-KQ12)",
              project: "p1",
              ...(update && { update }),
            },
          )}
        >
          <p>Lock the account after five tries.</p>
        </div>
        <p>Elsewhere</p>
        <Quotes />
      </ChatProvider>
    </ChatClientContext>,
  );
  const prose = screen.getByText("Lock the account after five tries.");
  act(() => {
    const range = document.createRange();
    range.selectNodeContents(prose);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  return prose;
}

test("right-clicking selected prose opens Copy, quote, Add to chat and Create ticket, and flags the body while open", async () => {
  const prose = setup();
  fireEvent.contextMenu(prose, { clientX: 40, clientY: 50 });
  const menu = await screen.findByRole("menu", { name: "Selection actions" });
  expect(
    screen.getAllByRole("menuitem").map((item) => item.textContent),
  ).toEqual([
    `Copy${chordLabel(["Mod", "C"])}`,
    "Copy as Markdown quote",
    `Add to chat${shortcutLabel("add-to-chat")}`,
    "Create ticket from selection…",
  ]);
  // The floating Add to chat bar steps aside (CSS on this flag) while open.
  expect(document.body.dataset.ctxOpen).toBe("");
  fireEvent.keyDown(menu, { key: "Escape" });
  await waitFor(() => expect(document.body.dataset.ctxOpen).toBeUndefined());
  expect(screen.queryByRole("menu")).toBeNull();
});

test("a right-click outside the quotable source leaves the menu alone", () => {
  setup();
  fireEvent.contextMenu(screen.getByText("Elsewhere"));
  expect(screen.queryByRole("menu")).toBeNull();
});

test("Copy writes the selected text", async () => {
  const prose = setup();
  fireEvent.contextMenu(prose);
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Copy(?!\s*as)/ }),
  );
  await waitFor(() =>
    expect(written.text).toEqual(["Lock the account after five tries."]),
  );
});

test("Copy as Markdown quote writes the selection as a block quote", async () => {
  const prose = setup();
  fireEvent.contextMenu(prose);
  fireEvent.click(
    await screen.findByRole("menuitem", { name: "Copy as Markdown quote" }),
  );
  await waitFor(() =>
    expect(written.text).toEqual(["> Lock the account after five tries."]),
  );
});

test("read-only selected text outside data-chat-source omits Add to chat", async () => {
  setup();
  const elsewhere = screen.getByText("Elsewhere");
  act(() => {
    const range = document.createRange();
    range.selectNodeContents(elsewhere);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  });
  fireEvent.contextMenu(elsewhere);
  await screen.findByRole("menu", { name: "Selection actions" });
  expect(
    screen.getAllByRole("menuitem").map((item) => item.textContent),
  ).toEqual([
    `Copy${chordLabel(["Mod", "C"])}`,
    "Copy as Markdown quote",
    "Create ticket from selection…",
  ]);
  expect(screen.queryByRole("menuitem", { name: /^Add to chat/ })).toBeNull();
});

test("Add to chat reuses the bar: it offers the Chats and quotes the selection into the one picked", async () => {
  const prose = setup();
  fireEvent.contextMenu(prose);
  fireEvent.click(
    await screen.findByRole("menuitem", { name: /^Add to chat/ }),
  );
  fireEvent.click(await screen.findByRole("menuitem", { name: "New Chat" }));
  expect(screen.getByRole("status", { name: "Quotes" }).textContent).toBe(
    "T-KQ12 · Description: Lock the account after five tries.",
  );
});

test("Create ticket from selection asks for New ticket with the quote and source link, saving nothing", async () => {
  const handler = vi.fn();
  setNewTicketHandler(handler);
  const prose = setup();
  fireEvent.contextMenu(prose);
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Create ticket from selection…",
    }),
  );
  expect(handler).toHaveBeenCalledWith({
    body: "> Lock the account after five tries.\n\nFrom [T-KQ12](ticketd://ticket/T-KQ12)\n",
    project: "p1",
    reference: "T-KQ12",
  });
});

test("Create ticket from selection inside an update names its author and age", async () => {
  const handler = vi.fn();
  setNewTicketHandler(handler);
  const prose = setup({
    author: "codex",
    at: new Date(Date.now() - 16 * 3_600_000).toISOString(),
  });
  fireEvent.contextMenu(prose);
  fireEvent.click(
    await screen.findByRole("menuitem", {
      name: "Create ticket from selection…",
    }),
  );
  expect(handler).toHaveBeenCalledWith({
    body: "> Lock the account after five tries.\n\nFrom [T-KQ12](ticketd://ticket/T-KQ12) · Update by codex, 16 h ago\n",
    project: "p1",
    reference: "T-KQ12",
  });
});

test("Create ticket from selection is disabled with its reason when workspace editing is blocked", async () => {
  const handler = vi.fn();
  setNewTicketHandler(handler, "The workspace is read-only.");
  const prose = setup();
  fireEvent.contextMenu(prose);
  const create = await screen.findByRole("menuitem", {
    name: /Create ticket from selection…/,
  });
  expect(create.getAttribute("aria-disabled")).toBe("true");
  expect(create.textContent).toContain("The workspace is read-only.");
  fireEvent.click(create);
  expect(handler).not.toHaveBeenCalled();
});

function stubHighlights() {
  const store = new Map<string, unknown>();
  vi.stubGlobal("CSS", { highlights: store });
  vi.stubGlobal(
    "Highlight",
    class {
      ranges: Range[];
      constructor(...ranges: Range[]) {
        this.ranges = ranges;
      }
    },
  );
  return store;
}

test("the selection stays painted while the menu is open and is removed on close", async () => {
  const store = stubHighlights();
  try {
    const prose = setup();
    fireEvent.contextMenu(prose);
    const menu = await screen.findByRole("menu", { name: "Selection actions" });
    const painted = store.get("ctx-selection") as { ranges: Range[] };
    expect(painted.ranges.map((range) => range.toString())).toEqual([
      "Lock the account after five tries.",
    ]);
    // WebKit drops the real selection when focus enters the menu.
    act(() => document.getSelection()?.removeAllRanges());
    expect(store.has("ctx-selection")).toBe(true);
    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(store.has("ctx-selection")).toBe(false));
    // Escape leaves the person's selection as it was.
    await waitFor(() =>
      expect(document.getSelection()?.toString()).toBe(
        "Lock the account after five tries.",
      ),
    );
  } finally {
    vi.unstubAllGlobals();
  }
});

test("a click outside the menu keeps the selection the click made", async () => {
  const store = stubHighlights();
  try {
    const prose = setup();
    fireEvent.contextMenu(prose);
    await screen.findByRole("menu", { name: "Selection actions" });
    act(() => document.getSelection()?.removeAllRanges());
    // Radix dismisses the menu on this press.
    fireEvent.pointerDown(screen.getByText("Elsewhere"));
    await waitFor(() => expect(store.has("ctx-selection")).toBe(false));
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect(document.getSelection()?.toString()).toBe("");
  } finally {
    vi.unstubAllGlobals();
  }
});

test("without the Custom Highlight API the menu still opens", async () => {
  const prose = setup();
  fireEvent.contextMenu(prose);
  expect(
    await screen.findByRole("menu", { name: "Selection actions" }),
  ).toBeTruthy();
});
