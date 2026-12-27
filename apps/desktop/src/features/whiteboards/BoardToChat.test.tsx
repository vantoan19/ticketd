// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, expect, it } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { SHOW_NOTE } from "@/features/chats/board-chat";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatClientContext } from "@/features/chats/client";
import { startChatTab } from "@/features/chats/chat-tab";
import { draftOf } from "@/features/chats/drafts";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { MainObjectTabsProvider } from "@/features/tabs/MainObjectTabsProvider";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { renderWithReads } from "@/test/render-with-reads";
import type { Note } from "./api";
import { Whiteboards, type NoteTarget } from "./Whiteboards";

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
const board = {
  id: "spring",
  name: "Spring collection",
  created_at: "2026-01-01T00:00:00Z",
};

let withdrawn: unknown[];
beforeEach(() => {
  withdrawn = [];
  const notes = [note("n1", "Wrap the bowls", 84), note("n2", "Gift box", 348)];
  mockIPC((command, args) => {
    if (command === "list_boards") return [board];
    if (command === "board_notes") return notes;
    if (command === "note_chats") return ["c1"];
    if (command === "set_note_withdrawn") withdrawn.push(args);
    return null;
  });
});
afterEach(() => {
  cleanup();
  clearMocks();
  localStorage.clear();
});

async function openBoard() {
  const client = createMockChatClient({
    chats: [
      { chat: chatState({ id: "c1", title: "Launch order" }), items: [] },
    ],
  });
  const registry = createOwnerTabsRegistry();
  const store = registry.forOwner({ kind: "board", id: "spring" });
  const page = (target: NoteTarget) => (
    <StatusLineRegion>
      <TooltipProvider>
        <ChatClientContext value={client}>
          <ChatProvider>
            <MainObjectTabsProvider registry={registry}>
              <Whiteboards
                board="spring"
                onBoard={() => {}}
                active
                target={target}
              />
            </MainObjectTabsProvider>
          </ChatProvider>
        </ChatClientContext>
      </TooltipProvider>
    </StatusLineRegion>
  );
  const view = renderWithReads(page({ noteId: "n1", key: 1 }));
  const selected = (await screen.findByText("Wrap the bowls")).closest(
    "article",
  )!;
  await waitFor(() => expect(selected.ariaCurrent).toBe("true"));
  return {
    client,
    store,
    selected,
    ask: (next: NoteTarget) => view.rerender(page(next)),
  };
}

/** The notes waiting in a Chat's message box. */
function going(client: ReturnType<typeof createMockChatClient>, id?: string) {
  return id ? draftOf(client, id).snapshot().notes : [];
}
const chatIds = (store: Awaited<ReturnType<typeof openBoard>>["store"]) =>
  store
    .snapshot()
    .open.flatMap((tab) => (tab.kind === "chat" ? [tab.chatId] : []));

for (const [way, add] of [
  [
    "the selection bar",
    (user: ReturnType<typeof userEvent.setup>) =>
      user.click(screen.getByRole("button", { name: /^Add to chat/ })),
  ],
  [
    "⌘L",
    (user: ReturnType<typeof userEvent.setup>) =>
      user.keyboard("{Meta>}l{/Meta}"),
  ],
] as const) {
  it(`adds the selected note by ${way} to the open Chat`, async () => {
    const user = userEvent.setup();
    const { client, store } = await openBoard();
    act(() =>
      store.open({ kind: "chat", chatId: "c1", title: "Launch order" }),
    );
    await add(user);
    await waitFor(() => expect(going(client, "c1")).toEqual(["n1"]));
    expect(chatIds(store)).toEqual(["c1"]);
  });

  it(`starts a Chat for the selected note added by ${way}`, async () => {
    const user = userEvent.setup();
    const { client, store } = await openBoard();
    await add(user);
    await waitFor(() => expect(chatIds(store)).toHaveLength(1));
    const [id] = chatIds(store);
    expect(id).toMatch(/^new:/);
    expect(going(client, id)).toEqual(["n1"]);
  });
}

it("lists a note's Chats in its menu and opens one", async () => {
  const user = userEvent.setup();
  const { store, selected } = await openBoard();
  fireEvent.contextMenu(selected);
  await user.click(
    await screen.findByRole("menuitem", { name: "Open “Launch order”" }),
  );
  expect(chatIds(store)).toEqual(["c1"]);
});

it("undoes a note that a Chat beside the board saved", async () => {
  const user = userEvent.setup();
  await openBoard();
  act(
    () =>
      void window.dispatchEvent(
        new CustomEvent(SHOW_NOTE, {
          detail: {
            boardId: "spring",
            noteId: "n2",
            kept: note("n2", "Gift box", 348),
          },
        }),
      ),
  );
  await user.keyboard("{Meta>}z{/Meta}");
  await waitFor(() =>
    expect(withdrawn).toMatchObject([
      { id: "n2", withdrawn: true, was: "Gift box" },
    ]),
  );
});

it("brings the notes added to a Chat into view", async () => {
  const user = userEvent.setup();
  await openBoard();
  const view = () =>
    document.querySelector<HTMLElement>(".react-flow__viewport")!.style
      .transform;
  // Zoomed in until the selected note has left the screen.
  await user.keyboard("++++++");
  const away = view();
  await user.keyboard("{Meta>}l{/Meta}");
  await waitFor(() => expect(view()).not.toBe(away));
});

it("says so when a message being sent takes no more notes", async () => {
  const user = userEvent.setup();
  const { client, store } = await openBoard();
  act(() => store.open({ kind: "chat", chatId: "c1", title: "Launch order" }));
  draftOf(client, "c1").save("send", () => new Promise(() => {}));
  await user.keyboard("{Meta>}l{/Meta}");
  await screen.findByText(/a message is being sent/);
  expect(going(client, "c1")).toEqual([]);
});

it("starts an empty Chat for added notes, leaving a closed draft where it is", async () => {
  const user = userEvent.setup();
  const { client, store } = await openBoard();
  const closed = startChatTab(client, store);
  const [old] = chatIds(store);
  draftOf(client, old!).setText("Half a thought", []);
  act(() => store.close(closed));
  await user.keyboard("{Meta>}l{/Meta}");
  await waitFor(() => expect(chatIds(store)).toHaveLength(1));
  const [id] = chatIds(store);
  expect(id).not.toBe(old);
  expect(draftOf(client, id!).snapshot().text).toBe("");
  expect(going(client, id)).toEqual(["n1"]);
});

it("says once why a linked note could not be opened", async () => {
  const error = "Couldn’t open the note: it is in Trash or no longer exists.";
  const { ask } = await openBoard();
  ask({ noteId: "gone", key: 2, error });
  expect((await screen.findByText(/in Trash or no longer/)).textContent).toBe(
    error,
  );
});
