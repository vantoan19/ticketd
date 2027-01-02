// @vitest-environment jsdom
import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useSyncExternalStore } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatProvider } from "@/features/chats/ChatProvider";
import { ChatTabStage } from "@/features/chats/ChatTabStage";
import { ChatClientContext } from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { renderWithReads } from "@/test/render-with-reads";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { MainObjectTabsPanel } from "./MainObjectTabsPanel";
import { MainObjectTabsProvider } from "./MainObjectTabsProvider";
import {
  createOwnerTabsRegistry,
  type MainObjectOwner,
  type OwnerTabs,
} from "./owner-tabs";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args?: unknown) => Promise<unknown>>(
    async () => null,
  ),
}));
vi.mock("@tauri-apps/api/core", () => bridge);
Element.prototype.scrollIntoView = () => {};
Element.prototype.hasPointerCapture = () => false;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

const board = { kind: "board" as const, id: "b1", label: "Spring collection" };

function Panel({
  owner = board,
  store,
}: {
  owner?: MainObjectOwner;
  store: OwnerTabs;
}) {
  const { open } = useSyncExternalStore(store.subscribe, store.snapshot);
  return (
    <>
      <button type="button" onClick={() => store.togglePanel()}>
        Show Tabs
      </button>
      <span data-testid="count">{open.length}</span>
      <MainObjectTabsPanel
        owner={owner}
        store={store}
        open={store.snapshot().panelOpen}
        width={520}
        canvasWidth={1400}
        expanded={false}
        onWidthChange={() => {}}
        onToggleExpand={() => {}}
        onOpenPanel={() => {}}
      />
    </>
  );
}

function setup(
  client = createMockChatClient({}),
  owner: MainObjectOwner = board,
) {
  const registry = createOwnerTabsRegistry();
  const store = registry.forOwner(owner);
  renderWithReads(
    <TooltipProvider>
      <ChatClientContext value={client}>
        <ChatProvider>
          <MainObjectTabsProvider
            registry={registry}
            extensions={{
              stageRenderers: {
                chat: ({ tab, active, store }) =>
                  tab.kind === "chat" && active ? (
                    <ChatTabStage
                      tab={tab}
                      store={store}
                      boardName="Spring collection"
                      {...(owner.kind === "board" && { boardId: owner.id })}
                    />
                  ) : null,
              },
            }}
          >
            <StatusLineRegion>
              <Panel owner={owner} store={store} />
            </StatusLineRegion>
          </MainObjectTabsProvider>
        </ChatProvider>
      </ChatClientContext>
    </TooltipProvider>,
  );
  return { client, store, registry };
}

const existing = () =>
  createMockChatClient({
    chats: [
      { chat: chatState({ id: "c1", title: "Launch order" }), items: [] },
      { chat: chatState({ id: "c2", title: "Cover photos" }), items: [] },
    ],
  });

async function newChat(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "New tab" }));
  await user.click(await screen.findByRole("menuitem", { name: "New Chat" }));
  return await screen.findByRole("textbox", { name: /message/i });
}

describe("Chat tabs beside a board", () => {
  test("a working file opens at its line from the Chat beside a Whiteboard", async () => {
    const client = createMockChatClient({
      chats: [
        {
          chat: chatState({ id: "c1", title: "Launch order" }),
          items: [
            {
              id: "answer",
              at: "2026-11-10T10:03:00Z",
              kind: "response",
              text: "See src/launch.ts:2 for the order.",
              state: "complete",
            },
          ],
        },
      ],
    });
    vi.spyOn(client, "hasLocalFile").mockResolvedValue(true);
    vi.spyOn(client, "previewLocalFile").mockResolvedValue({
      kind: "text",
      text: "// First\n// Cover photos",
    });
    const { store } = setup(client);
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });
    const link = await screen.findByRole("button", { name: "src/launch.ts:2" });
    const user = userEvent.setup();
    await user.click(link);
    await waitFor(() =>
      expect(
        document.querySelector('[aria-current="location"]')?.textContent,
      ).toBe("// Cover photos"),
    );
    expect(client.previewLocalFile).toHaveBeenCalledWith("c1", "src/launch.ts");
    const back = screen.getByRole("button", { name: "Back to Launch order" });
    await user.click(back);
    expect(store.snapshot().panelOpen).toBe(true);
    await user.click(link);
    await screen.findByRole("button", { name: "Back to Launch order" });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("tab", { name: "launch.ts" })).toBeNull();
    expect(screen.getByRole("tab", { name: "Launch order" })).toBeTruthy();
  });

  test.each([board, { kind: "ticket" as const, id: "T-1", label: "T-1" }])(
    "a Chat beside a $kind stays on screen when its own Tabs were left open",
    async (owner) => {
      // The width of a side panel: too narrow for a second panel inside it.
      vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(410);
      const { store, registry } = setup(existing(), owner);
      // As the Chats screen leaves it: its Tabs open, with something in them.
      const own = registry.forOwner({ kind: "chat", id: "c1" });
      own.open({
        kind: "record",
        recordKind: "ticket",
        id: "T-2",
        reference: "T-2",
        title: "T-2",
      });
      own.setPanelOpen(true);
      registry.setPanelOpen(true);
      act(() => {
        store.open({ kind: "chat", chatId: "c1", title: "Launch order" });
        store.setPanelOpen(true);
      });

      const box = await screen.findByRole("textbox", { name: /message/i });
      expect(box.closest("[inert]")).toBeNull();
    },
  );

  test("a new Chat takes the place of an unused one; a written one stays, with its words", async () => {
    const user = userEvent.setup();
    const { store } = setup();
    await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    await newChat(user);
    await newChat(user);
    expect(store.snapshot().open).toHaveLength(1);

    await user.type(screen.getByRole("textbox", { name: /message/i }), "Hold");
    await newChat(user);
    expect(store.snapshot().open).toHaveLength(2);
    await user.click(screen.getAllByRole("tab")[0]!);
    expect(
      (screen.getByRole("textbox", { name: /message/i }) as HTMLTextAreaElement)
        .value,
    ).toBe("Hold");
  });

  test("the first message makes the Chat, and the tab holds it", async () => {
    const user = userEvent.setup();
    const { client, store } = setup();
    const create = vi.spyOn(client, "createChat");
    await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    const box = await newChat(user);
    await user.type(box, "What should the sample pack hold?");
    await user.click(await screen.findByRole("button", { name: /^send/i }));

    await waitFor(() => expect(create).toHaveBeenCalledTimes(1));
    expect(create.mock.calls[0]![0]).toMatchObject({ folder: null, links: [] });
    await waitFor(() => {
      const [tab] = store.snapshot().open;
      expect(tab?.kind === "chat" && !tab.chatId.startsWith("new:")).toBe(true);
    });
    expect(
      await screen.findByRole("button", { name: /^Open .* as main view$/ }),
    ).toBeTruthy();
  });

  test("an open Chat sends from the tab, and + brings it back after closing", async () => {
    const user = userEvent.setup();
    const client = existing();
    const send = vi.spyOn(client, "send");
    const { store } = setup(client);
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });
    const box = await screen.findByRole("textbox", { name: /message/i });
    await user.type(box, "Photos first?{Enter}");
    await waitFor(() => expect(send).toHaveBeenCalled());

    await user.click(
      screen.getByRole("button", { name: "Close Launch order" }),
    );
    await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    if (!store.snapshot().panelOpen)
      await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    await user.click(screen.getByRole("button", { name: "New tab" }));
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByText("Cover photos")).toBeNull();
    await user.click(within(menu).getByText("Launch order"));
    expect(store.snapshot().open).toMatchObject([
      { kind: "chat", chatId: "c1" },
    ]);
  });

  test("a Chat's menu copies its link; a New Chat has none yet", async () => {
    const user = userEvent.setup();
    const { store } = setup(existing());
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });
    await user.click(
      await screen.findByRole("button", { name: "Actions for Launch order" }),
    );
    await user.click(screen.getByRole("menuitem", { name: "Copy link" }));
    expect(await navigator.clipboard.readText()).toBe(
      "[Launch order](ticketd://chat/c1)",
    );

    await newChat(user);
    await user.click(
      screen.getByRole("button", { name: "Actions for New Chat" }),
    );
    expect(
      screen
        .getByRole("menuitem", { name: "Copy link" })
        .getAttribute("aria-disabled"),
    ).toBe("true");
  });

  test("the listed notes go with the next message, and only those", async () => {
    const user = userEvent.setup();
    const note = (id: string, body: string) => ({
      id,
      board_id: "b1",
      body,
      x: 0,
      y: 0,
      width: 240,
      color: null,
      created_at: "",
    });
    bridge.invoke.mockImplementation(async (command, args) => {
      if (command === "list_boards")
        return [{ id: "b1", name: "Spring collection", created_at: "" }];
      const { id } = (args ?? {}) as { id?: string };
      if (command === "show_note") return note(id!, `**Note** ${id}`);
      return null;
    });
    const client = existing();
    const send = vi.spyOn(client, "send");
    const { store } = setup(client);
    draftOf(client, "c1").addNotes(["n1", "n2"]);
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });

    const tray = await screen.findByRole("group", {
      name: "Goes with your next message",
    });
    expect(await within(tray).findByText("Note n2")).toBeTruthy();
    await user.click(
      within(tray).getAllByRole("button", { name: "Leave this note out" })[0]!,
    );
    await user.type(
      screen.getByRole("textbox", { name: /message/i }),
      "These?{Enter}",
    );
    await waitFor(() => expect(send).toHaveBeenCalled());
    expect(send.mock.calls[0]![7]).toEqual(["n2"]);
    await waitFor(() =>
      expect(
        screen.queryByRole("group", { name: "Goes with your next message" }),
      ).toBeNull(),
    );
  });

  test("a note that cannot be read just now stays; a gone one leaves", async () => {
    bridge.invoke.mockImplementation(async (command, args) => {
      if (command === "list_boards")
        return [{ id: "b1", name: "Spring collection", created_at: "" }];
      const { id } = (args ?? {}) as { id?: string };
      if (command === "show_note")
        throw {
          code: id === "trashed" ? "not_found" : "unavailable",
          message: "x",
        };
      return null;
    });
    const client = existing();
    const { store } = setup(client);
    draftOf(client, "c1").addNotes(["busy", "trashed"]);
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });

    await waitFor(() =>
      expect(draftOf(client, "c1").snapshot().notes).toEqual(["busy"]),
    );
    expect(await screen.findByText("Couldn't load the note")).toBeTruthy();
  });

  test("a New Chat's tab shows the harness its message box will use", async () => {
    const user = userEvent.setup();
    // Nobody picked a harness yet: the message box takes the first usable one.
    setup();
    const mark = (within: Element) =>
      within.querySelector(".harness-mark svg")?.getAttribute("viewBox");
    await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    await newChat(user);
    const picker = await screen.findByRole("button", {
      name: /^Claude Code, model/,
    });
    const tab = screen.getByRole("tab", { name: /New Chat/ });
    await waitFor(() => expect(mark(tab)).toBe(mark(picker)));
    const claude = mark(tab);
    expect(claude).toBeTruthy();

    await user.click(picker);
    await user.click(await screen.findByRole("tab", { name: "Codex" }));
    const switched = await screen.findByRole("button", {
      name: /^Codex, model/,
      hidden: true,
    });
    await waitFor(() => expect(mark(tab)).toBe(mark(switched)));
    expect(mark(tab)).not.toBe(claude);
  });

  test("an edited message's new Chat opens beside the board, with its notes", async () => {
    const user = userEvent.setup();
    const source = chatState({ id: "c1", title: "Launch order" });
    const client = createMockChatClient({
      chats: [
        {
          chat: { ...source, editable_message_ids: ["u1"] },
          items: [
            {
              id: "u1",
              at: "2026-12-28T10:00:00Z",
              kind: "user",
              text: "Photos first?",
              delivery: "delivered",
              turn_id: "t1",
            },
          ],
        },
      ],
    });
    client.sharedNotes = async () => [
      {
        message_id: "u1",
        notes: [
          {
            note_id: "n1",
            board_id: "b1",
            color: null,
            body: "Paper close-ups",
            changed: false,
            gone: false,
          },
        ],
      },
    ];
    const branch = vi.spyOn(client, "branchFromMessage");
    const { store } = setup(client);
    store.open({ kind: "chat", chatId: "c1", title: "Launch order" });

    await user.click(
      await screen.findByRole("button", { name: "Edit message" }),
    );
    const box = screen.getByRole("textbox", { name: /message/i });
    await user.clear(box);
    await user.type(box, "Prices first?");
    await user.click(screen.getByRole("button", { name: "Send in new Chat" }));

    await waitFor(() => expect(branch).toHaveBeenCalledTimes(1));
    expect(branch.mock.calls[0]![0]).toMatchObject({ notes: ["n1"] });
    const { chat_id } = await branch.mock.results[0]!.value;
    await waitFor(() =>
      expect(store.snapshot()).toMatchObject({
        open: [{ chatId: "c1" }, { chatId: chat_id }],
        active: store.snapshot().open[1]?.key,
      }),
    );
    expect(
      await screen.findByRole("tab", { name: /Prices first/, selected: true }),
    ).toBeTruthy();
  });

  test("a ticket's + offers no Chat", async () => {
    const user = userEvent.setup();
    setup(existing(), { kind: "ticket", id: "T-14" });
    await user.click(screen.getByRole("button", { name: "Show Tabs" }));
    await user.click(screen.getByRole("button", { name: "New tab" }));
    const menu = await screen.findByRole("menu");
    expect(within(menu).queryByText("New Chat")).toBeNull();
    expect(within(menu).getByText("Terminal")).toBeTruthy();
  });
});
