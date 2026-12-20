// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, test, vi } from "vitest";
import { ChatTabsPanel } from "@/features/chats/ChatTabsPanel";
import { createTerminalTarget } from "@/features/tabs/tab-targets";
import {
  ChatClientContext,
  type ChatClient,
  type ChatSnapshot,
} from "@/features/chats/client";
import { TabsPlusMenu } from "@/features/tabs/TabsPlusMenu";
import type { XtermHandle, XtermHandleFactory } from "@/features/tabs/terminal";
import {
  TerminalClientContext,
  type TerminalClient,
  type TerminalEventHandler,
  type TerminalInfo,
} from "@/lib/api/terminal";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
});

const stubXtermFactory: XtermHandleFactory = () => {
  const handle: XtermHandle = {
    cols: 80,
    rows: 24,
    write() {},
    reset() {},
    focus() {},
    fit() {
      return { cols: 80, rows: 24 };
    },
    setTheme() {},
    hasSelection() {
      return false;
    },
    getSelection() {
      return "";
    },
    paste() {},
    onData() {
      return () => {};
    },
    attachCustomKeyEventHandler() {},
    registerOsc133Handler() {
      return () => {};
    },
    dispose() {},
  };
  return handle;
};

const minimalChatClient = {} as ChatClient;

const chatSnapshot: ChatSnapshot = {
  chat: {
    id: "chat-term-1",
    title: "Fix cache",
    folder: { path: "/Users/dev/repo", kind: "folder" },
    harness: { id: "claude-code", name: "Claude Code" },
    activity: "idle",
    has_composer: true,
    retention: "active",
    links: [],
    sub_agents: [],
    background_tasks: [],
  },
  items: [],
  earlier: false,
  history_start: null,
} as unknown as ChatSnapshot;

function createStatefulTerminalClient() {
  let nextId = 1;
  const sessions = new Map<
    string,
    { info: TerminalInfo; handler: TerminalEventHandler | null }
  >();

  const client: TerminalClient = {
    resolveFolder: vi.fn(),
    spawn: vi.fn(async (owner, options, onEvent) => {
      const id = `pty-${nextId++}`;
      const info: TerminalInfo = {
        id,
        owner,
        folder: options.folderOverride ?? "/Users/dev/repo",
        shell_name: "zsh",
        title: "zsh",
        status: { kind: "running" },
        hidden_from_agents: false,
        order: nextId,
      };
      sessions.set(id, { info, handler: onEvent });
      return info;
    }),
    attach: vi.fn(async (id, onEvent) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error("not found");
      entry.handler = onEvent;
      return entry.info;
    }),
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    close: vi.fn(async (id) => sessions.delete(id)),
    restart: vi.fn(async (id, _cols, _rows, onEvent) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error("not found");
      entry.info = {
        ...entry.info,
        title: entry.info.shell_name,
        status: { kind: "running" },
      };
      entry.handler = onEvent;
      return entry.info;
    }),
    list: vi.fn(async (owner) =>
      [...sessions.values()]
        .map((entry) => entry.info)
        .filter(
          (info) =>
            !owner ||
            (info.owner.kind === owner.kind && info.owner.id === owner.id),
        ),
    ),
    setHidden: vi.fn(async (id, hidden) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error("not found");
      entry.info = { ...entry.info, hidden_from_agents: hidden };
      return entry.info;
    }),
    runningForOwner: vi.fn(async (owner) =>
      [...sessions.values()]
        .map((entry) => entry.info)
        .filter(
          (info) =>
            info.owner.kind === owner.kind &&
            info.owner.id === owner.id &&
            info.status.kind === "running",
        ),
    ),
    closeOwner: vi.fn(async () => 0),
    runningInFolder: vi.fn(async () => []),
    closeInFolder: vi.fn(async () => 0),
    readOutput: vi.fn(),
    settings: vi.fn(async () => ({ default_folder: null })),
    setSettings: vi.fn(async (settings) => settings),
  };

  return {
    client,
    emit(id: string, event: Parameters<TerminalEventHandler>[0]) {
      act(() => {
        sessions.get(id)?.handler?.(event);
      });
    },
  };
}

describe("TabsPlusMenu", () => {
  test("offers Terminal, Terminal in…, and Browser only when supported", async () => {
    const user = userEvent.setup();
    const onNewTerminal = vi.fn();
    const onNewBrowser = vi.fn();
    const chooseFolder = vi.fn(async () => "/tmp/custom-dir");

    const { rerender } = render(
      <TabsPlusMenu
        onNewTerminal={onNewTerminal}
        onNewBrowser={onNewBrowser}
        browserSupported
        chooseFolder={chooseFolder}
      />,
    );

    await user.click(screen.getByRole("button", { name: "New tab" }));
    expect(screen.getByRole("menuitem", { name: /Terminal$/ })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Terminal in…" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Browser" })).toBeTruthy();

    await user.click(screen.getByRole("menuitem", { name: "Terminal in…" }));
    await waitFor(() =>
      expect(onNewTerminal).toHaveBeenCalledWith("/tmp/custom-dir"),
    );

    // Linux hides Browser while keeping both Terminal entries
    rerender(
      <TabsPlusMenu
        onNewTerminal={onNewTerminal}
        onNewBrowser={onNewBrowser}
        browserSupported={false}
        chooseFolder={chooseFolder}
      />,
    );
    await user.click(screen.getByRole("button", { name: "New tab" }));
    expect(screen.getByRole("menuitem", { name: "Terminal in…" })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: "Browser" })).toBeNull();
  });
});

describe("ChatTabsPanel terminal lifecycle & Hide from agents", () => {
  test("spawns from +, toggles Hide from agents, keeps PTY alive on panel close, and closes PTY on tab close", async () => {
    const user = userEvent.setup();
    const mock = createStatefulTerminalClient();
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: "chat-term-1",
    });
    store.setPanelOpen(true);

    const { rerender } = render(
      <ChatClientContext value={minimalChatClient}>
        <TerminalClientContext value={mock.client}>
          <ChatTabsPanel
            open
            snapshot={chatSnapshot}
            store={store}
            width={520}
            canvasWidth={1400}
            expanded={false}
            onWidthChange={() => {}}
            onToggleExpand={() => {}}
            createTerminalHandle={stubXtermFactory}
          />
        </TerminalClientContext>
      </ChatClientContext>,
    );

    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Terminal" }));

    await waitFor(() => {
      expect(mock.client.spawn).toHaveBeenCalledWith(
        { kind: "chat", id: "chat-term-1" },
        { folderOverride: null, cols: 80, rows: 24 },
        expect.any(Function),
      );
    });

    const tab = await screen.findByRole("tab", { name: "zsh" });
    expect(tab.querySelector("[data-terminal-running-dot]")).toBeTruthy();

    // Right-click opens Hide from agents above Close tab
    fireEvent.contextMenu(tab);
    const menu = await screen.findByRole("menu", { name: "zsh actions" });
    await user.click(
      within(menu).getByRole("menuitem", { name: "Hide from agents" }),
    );

    await waitFor(() => {
      expect(mock.client.setHidden).toHaveBeenCalledWith("pty-1", true);
    });
    expect(tab.querySelector("[data-terminal-hidden-icon]")).toBeTruthy();
    expect(screen.getByText("Hidden from agents")).toBeTruthy();

    // Opening context menu again shows "Show to agents"
    fireEvent.contextMenu(tab);
    const updatedMenu = await screen.findByRole("menu", {
      name: "zsh actions",
    });
    expect(
      within(updatedMenu).getByRole("menuitem", { name: "Show to agents" }),
    ).toBeTruthy();
    await user.keyboard("{Escape}");

    // Closing Tabs panel keeps backend terminal alive
    rerender(
      <ChatClientContext value={minimalChatClient}>
        <TerminalClientContext value={mock.client}>
          <ChatTabsPanel
            open={false}
            snapshot={chatSnapshot}
            store={store}
            width={520}
            canvasWidth={1400}
            expanded={false}
            onWidthChange={() => {}}
            onToggleExpand={() => {}}
            createTerminalHandle={stubXtermFactory}
          />
        </TerminalClientContext>
      </ChatClientContext>,
    );
    expect(mock.client.close).not.toHaveBeenCalled();

    // Reopening Tabs panel reattaches to the running PTY
    rerender(
      <ChatClientContext value={minimalChatClient}>
        <TerminalClientContext value={mock.client}>
          <ChatTabsPanel
            open
            snapshot={chatSnapshot}
            store={store}
            width={520}
            canvasWidth={1400}
            expanded={false}
            onWidthChange={() => {}}
            onToggleExpand={() => {}}
            createTerminalHandle={stubXtermFactory}
          />
        </TerminalClientContext>
      </ChatClientContext>,
    );
    await waitFor(() => {
      expect(mock.client.attach).toHaveBeenCalledWith(
        "pty-1",
        expect.any(Function),
      );
    });

    // Closing the tab explicitly closes the backend terminal
    await user.click(screen.getByRole("button", { name: "Close zsh" }));
    await waitFor(() => {
      expect(mock.client.close).toHaveBeenCalledWith("pty-1");
    });
  });

  test("persists terminal tab metadata locally without stale PTY IDs across relaunch", () => {
    const store = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: "chat-persist",
    });
    const target = createTerminalTarget({
      folderOverride: "/tmp/work",
      cwd: "/tmp/work",
      liveTerminalId: "live-pty-99",
      title: "npm run dev",
      shellName: "zsh",
      hiddenFromAgents: true,
    });
    store.open(target, { keep: true });

    const reloaded = createOwnerTabsRegistry()
      .forOwner({ kind: "chat", id: "chat-persist" })
      .snapshot();
    expect(reloaded.open).toHaveLength(1);
    const restored = reloaded.open[0];
    expect(restored?.kind).toBe("terminal");
    if (restored?.kind === "terminal") {
      expect(restored.folderOverride).toBe("/tmp/work");
      expect(restored.hiddenFromAgents).toBe(true);
      expect(restored.liveTerminalId).toBeUndefined();
    }
  });
});
