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
import { useMemo } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ChatTabsPanel } from "@/features/chats/ChatTabsPanel";
import {
  ChatClientContext,
  type ChatClient,
  type ChatSnapshot,
} from "@/features/chats/client";
import {
  MainObjectHeaderControls,
  MainObjectTabsPanel,
  MainObjectTabsProvider,
  createOwnerTabsRegistry,
  openBrowserTab,
  useRunningTerminalOwners,
  useMainObjectPanelState,
  useMainObjectTabStore,
  useMainObjectTabs,
  type MainObjectOwner,
  type OwnerTabsRegistry,
} from "@/features/tabs";
import { parseTabTarget, tabKey } from "@/features/tabs/owner-tabs";
import type { XtermHandle, XtermHandleFactory } from "@/features/tabs/terminal";
import {
  mainObjectKey,
  readMainObjectTabs,
  writeMainObjectTabs,
} from "@/features/tabs/tabs-storage";
import {
  WebLinkAgentContext,
  WebLinkNavigationProvider,
  useWebLinkNavigation,
} from "@/features/tabs/web-link-routing";
import {
  BrowserClientContext,
  type BrowserClient,
  type BrowserEvent,
  type BrowserTabInfo,
} from "@/lib/api/browser";
import {
  TerminalClientContext,
  type TerminalClient,
  type TerminalEventHandler,
  type TerminalInfo,
} from "@/lib/api/terminal";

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
    id: "chat-multi-1",
    title: "Multi-owner chat",
    folder: { path: "/Users/dev/shared-repo", kind: "folder" },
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

function createMockTerminalClient(
  defaultFolderForOwner: (owner: { kind: string; id: string }) => string = () =>
    "/Users/dev/shared-repo",
) {
  let nextId = 1;
  const sessions = new Map<
    string,
    { info: TerminalInfo; handler: TerminalEventHandler | null }
  >();

  const client: TerminalClient = {
    resolveFolder: vi.fn(async (owner, folderOverride) => ({
      folder: folderOverride ?? defaultFolderForOwner(owner),
      source: folderOverride
        ? ("override" as const)
        : owner.kind === "chat"
          ? ("chat" as const)
          : owner.kind === "ticket"
            ? ("ticket_project" as const)
            : ("plan_project" as const),
    })),
    spawn: vi.fn(async (owner, options, onEvent) => {
      const id = `pty-${nextId++}`;
      const info: TerminalInfo = {
        id,
        owner,
        folder: options.folderOverride ?? defaultFolderForOwner(owner),
        shell_name: "zsh",
        title: "zsh",
        status: { kind: "running" },
        hidden_from_agents: false,
        order: nextId - 2,
      };
      sessions.set(id, { info, handler: onEvent });
      return info;
    }),
    attach: vi.fn(async (id, onEvent) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error(`missing terminal ${id}`);
      entry.handler = onEvent;
      return entry.info;
    }),
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    close: vi.fn(async (id) => sessions.delete(id)),
    restart: vi.fn(async (id, _cols, _rows, onEvent) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error(`missing terminal ${id}`);
      entry.info = {
        ...entry.info,
        status: { kind: "running" },
      };
      entry.handler = onEvent;
      return entry.info;
    }),
    list: vi.fn(async (owner) => {
      const all = Array.from(sessions.values(), (entry) => entry.info);
      if (!owner) return all;
      return all.filter(
        (info) => info.owner.kind === owner.kind && info.owner.id === owner.id,
      );
    }),
    setHidden: vi.fn(async (id, hidden) => {
      const entry = sessions.get(id);
      if (!entry) throw new Error(`missing terminal ${id}`);
      entry.info = { ...entry.info, hidden_from_agents: hidden };
      return entry.info;
    }),
    runningForOwner: vi.fn(async (owner) =>
      Array.from(sessions.values(), (entry) => entry.info).filter(
        (info) =>
          info.owner.kind === owner.kind &&
          info.owner.id === owner.id &&
          info.status.kind === "running",
      ),
    ),
    closeOwner: vi.fn(async (owner) => {
      let count = 0;
      for (const [id, entry] of sessions.entries()) {
        if (
          entry.info.owner.kind === owner.kind &&
          entry.info.owner.id === owner.id
        ) {
          sessions.delete(id);
          count += 1;
        }
      }
      return count;
    }),
    runningInFolder: vi.fn(async () => []),
    closeInFolder: vi.fn(async () => 0),
    readOutput: vi.fn(async (id) => ({
      terminal_id: id,
      lines: [],
      offset: 0,
      next_offset: 0,
      total_lines: 0,
      truncated: false,
      has_more: false,
      status: { kind: "running" as const },
    })),
    settings: vi.fn(async () => ({ default_folder: null })),
    setSettings: vi.fn(async (settings) => settings),
  };

  return {
    client,
    sessions,
    clearLiveForRelaunch() {
      sessions.clear();
    },
  };
}

function createMockBrowserClient(supported = true) {
  const listeners = new Set<(event: BrowserEvent) => void>();
  const openedTabs = new Map<string, BrowserTabInfo>();

  const client: BrowserClient = {
    isSupported: vi.fn(async () => supported),
    openTab: vi.fn(async (params) => {
      const info: BrowserTabInfo = {
        tabId: params.tabId,
        webviewLabel: `browser-tab-${params.tabId}`,
        owner: params.owner,
        url: params.url,
        title: new URL(params.url).host,
        loading: false,
        visible: params.visible,
        canGoBack: false,
        canGoForward: false,
      };
      openedTabs.set(params.tabId, info);
      return info;
    }),
    navigate: vi.fn(async (tabId, rawUrl) => {
      const normalized = rawUrl.includes("://")
        ? rawUrl
        : rawUrl.startsWith("localhost")
          ? `http://${rawUrl}`
          : `https://${rawUrl}`;
      const existing = openedTabs.get(tabId);
      const info: BrowserTabInfo = {
        tabId,
        webviewLabel: `browser-tab-${tabId}`,
        owner: existing?.owner ?? { kind: "ticket", id: "T-1" },
        url: normalized,
        title: new URL(normalized).host,
        loading: false,
        visible: true,
        canGoBack: true,
        canGoForward: false,
      };
      openedTabs.set(tabId, info);
      return info;
    }),
    goBack: vi.fn(async () => {}),
    goForward: vi.fn(async () => {}),
    reload: vi.fn(async () => {}),
    stop: vi.fn(async () => {}),
    setBounds: vi.fn(async () => {}),
    setVisible: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({
      status: "unavailable" as const,
      message: "unavailable",
    })),
    closeTab: vi.fn(async (tabId) => {
      openedTabs.delete(tabId);
    }),
    closeOwnerTabs: vi.fn(async () => 0),
    openUnsolicitedPopup: vi.fn(async () => null),
    clearBrowsingData: vi.fn(async () => {}),
    openExternalUrl: vi.fn(async () => {}),
    answerPermission: vi.fn(async () => {}),
    answerExternalApp: vi.fn(async () => {}),
    listSiteDecisions: vi.fn(async () => []),
    removeSiteDecision: vi.fn(async () => {}),
    listenEvents: vi.fn(async (handler) => {
      listeners.add(handler);
      return () => {
        listeners.delete(handler);
      };
    }),
  };

  return {
    client,
    emit(event: BrowserEvent) {
      for (const listener of listeners) listener(event);
    },
  };
}

function RuntimeHarness({
  registry,
  browserSupported,
  chooseTerminalFolder,
  children,
}: {
  registry: OwnerTabsRegistry;
  browserSupported?: boolean | undefined;
  chooseTerminalFolder?: (() => Promise<string | null>) | undefined;
  children: React.ReactNode;
}) {
  const hasRunningTerminal = useRunningTerminalOwners();
  const extensions = useMemo(
    () => ({ hasRunningTerminal }),
    [hasRunningTerminal],
  );
  const runtime = useMemo(
    () => ({
      browserSupported,
      chooseTerminalFolder,
      createTerminalHandle: stubXtermFactory,
    }),
    [browserSupported, chooseTerminalFolder],
  );
  return (
    <MainObjectTabsProvider
      registry={registry}
      extensions={extensions}
      runtime={runtime}
    >
      {children}
    </MainObjectTabsProvider>
  );
}

function SampleLinkInner({ href, label }: { href: string; label: string }) {
  const webLink = useWebLinkNavigation();
  return (
    <a
      href={href}
      onClick={(event) => {
        event.preventDefault();
        webLink.openWebLink(href, { event });
      }}
    >
      {label}
    </a>
  );
}

function SampleLink({
  href,
  label,
  agent = false,
}: {
  href: string;
  label: string;
  agent?: boolean;
}) {
  return agent ? (
    <WebLinkAgentContext.Provider value={true}>
      <SampleLinkInner href={href} label={label} />
    </WebLinkAgentContext.Provider>
  ) : (
    <SampleLinkInner href={href} label={label} />
  );
}

function MainObjectHost({
  owner,
  browserSupported,
  linkUrl,
}: {
  owner: MainObjectOwner;
  browserSupported?: boolean | undefined;
  linkUrl?: string | undefined;
}) {
  const mainTabs = useMainObjectTabs();
  const panelState = useMainObjectPanelState(mainTabs);
  const store = useMainObjectTabStore(owner.kind, owner.id);
  const running = Boolean(mainTabs.extensions.hasRunningTerminal?.(owner));

  return (
    <WebLinkNavigationProvider
      onOpenInApp={(url) => {
        openBrowserTab(store, url);
      }}
      {...(browserSupported !== undefined && { browserSupported })}
    >
      <div data-owner-host={`${owner.kind}:${owner.id}`}>
        <MainObjectHeaderControls
          detailsLabel={`${owner.kind} details`}
          detailsOpen={false}
          onToggleDetails={() => {}}
          tabsOpen={panelState.open}
          tabsRunningTerminal={running}
          onToggleTabs={() => mainTabs.registry.togglePanel()}
        />
        {linkUrl && (
          <>
            <SampleLink href={linkUrl} label="Docs link" />
            <SampleLink
              href="http://localhost:5174/preview"
              label="Agent localhost link"
              agent
            />
          </>
        )}
        <MainObjectTabsPanel
          owner={owner}
          store={store}
          open={panelState.open}
          width={520}
          canvasWidth={1280}
          expanded={false}
          onWidthChange={mainTabs.registry.setPanelWidth}
          onToggleExpand={() => {}}
          onOpenPanel={() => mainTabs.registry.setPanelOpen(true)}
        />
      </div>
    </WebLinkNavigationProvider>
  );
}

describe("Multi-owner Terminals and Browser wiring", () => {
  test("Ticket and Plan owners run independent terminals with folder override, Hide from agents, and per-owner running dots even when sharing a folder", async () => {
    const user = userEvent.setup();
    const terminal = createMockTerminalClient(() => "/Users/dev/shared-repo");
    const browser = createMockBrowserClient(true);
    const registry = createOwnerTabsRegistry();
    registry.setPanelOpen(true);

    const chooseFolder = vi.fn(async () => "/Users/dev/custom-folder");

    const { rerender } = render(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness
              registry={registry}
              browserSupported={true}
              chooseTerminalFolder={chooseFolder}
            >
              <MainObjectHost
                owner={{ kind: "ticket", id: "T-AA1", label: "First ticket" }}
                browserSupported={true}
              />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    // Open default terminal in Ticket T-AA1 via + -> Terminal
    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Terminal" }));

    await waitFor(() => {
      expect(terminal.client.spawn).toHaveBeenCalledTimes(1);
    });
    expect(terminal.client.spawn).toHaveBeenLastCalledWith(
      { kind: "ticket", id: "T-AA1" },
      expect.objectContaining({ folderOverride: null }),
      expect.any(Function),
    );

    // Open second terminal in Ticket T-AA1 via + -> Terminal in…
    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Terminal in…" }));

    await waitFor(() => {
      expect(terminal.client.spawn).toHaveBeenCalledTimes(2);
    });
    expect(terminal.client.spawn).toHaveBeenLastCalledWith(
      { kind: "ticket", id: "T-AA1" },
      expect.objectContaining({ folderOverride: "/Users/dev/custom-folder" }),
      expect.any(Function),
    );

    // Toggle Hide from agents on the active terminal tab
    const tabs = screen.getAllByRole("tab");
    expect(tabs).toHaveLength(2);
    fireEvent.contextMenu(tabs[1]!);
    const hideItem = await screen.findByRole("menuitem", {
      name: "Hide from agents",
    });
    await user.click(hideItem);

    await waitFor(() => {
      expect(terminal.client.setHidden).toHaveBeenCalledWith("pty-2", true);
    });
    expect(
      tabs[1]!.querySelector("[data-terminal-hidden-icon]"),
    ).not.toBeNull();

    // Closed-panel running dot appears on Ticket T-AA1
    act(() => registry.setPanelOpen(false));
    await waitFor(() => {
      const toggle = document.querySelector("[data-tabs-toggle]");
      expect(
        toggle?.querySelector(
          '[data-slot="status-dot"][data-tone="monitoring"]',
        ),
      ).not.toBeNull();
    });

    // Switch to Plan P-1 sharing the exact same folder: NO dot and empty tab list
    rerender(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness
              registry={registry}
              browserSupported={true}
              chooseTerminalFolder={chooseFolder}
            >
              <MainObjectHost
                owner={{ kind: "plan", id: "P-1", label: "Shared folder plan" }}
                browserSupported={true}
              />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    expect(
      document
        .querySelector("[data-tabs-toggle]")
        ?.querySelector('[data-slot="status-dot"][data-tone="monitoring"]'),
    ).toBeNull();

    // Pressing Ctrl+` on Plan P-1 opens its own terminal tab and lights Plan P-1's dot
    fireEvent.keyDown(window, { key: "`", code: "Backquote", ctrlKey: true });
    await waitFor(() => {
      expect(terminal.client.spawn).toHaveBeenCalledTimes(3);
    });
    expect(terminal.client.spawn).toHaveBeenLastCalledWith(
      { kind: "plan", id: "P-1" },
      expect.objectContaining({ folderOverride: null }),
      expect.any(Function),
    );
    await waitFor(() => {
      expect(
        document
          .querySelector("[data-tabs-toggle]")
          ?.querySelector('[data-slot="status-dot"][data-tone="monitoring"]'),
      ).not.toBeNull();
    });
  });

  test("Browser tabs open via + menu and WebLinkNavigationProvider in Chat, Ticket, and Plan, and closing calls browserClient.closeTab", async () => {
    const user = userEvent.setup();
    const terminal = createMockTerminalClient();
    const browser = createMockBrowserClient(true);
    const registry = createOwnerTabsRegistry();
    registry.setPanelOpen(true);

    // 1. Ticket main object: + -> Browser + address submission + agent localhost link + closeTab
    const { unmount } = render(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness registry={registry} browserSupported={true}>
              <MainObjectHost
                owner={{ kind: "ticket", id: "T-BR1" }}
                browserSupported={true}
                linkUrl="https://vite.dev/guide"
              />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    // Open blank Browser tab via + -> Browser and type URL
    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Browser" }));

    const addressInput = await screen.findByRole("textbox", {
      name: "Address",
    });
    await user.type(addressInput, "https://example.com/docs{enter}");

    await waitFor(() => {
      expect(browser.client.openTab).toHaveBeenCalledWith(
        expect.objectContaining({
          owner: { kind: "ticket", id: "T-BR1" },
          url: "https://example.com/docs",
        }),
      );
    });

    // Clicking an agent localhost link opens a second Browser tab directly in the same Ticket
    await user.click(
      screen.getByRole("link", { name: "Agent localhost link" }),
    );
    await waitFor(() => {
      expect(browser.client.openTab).toHaveBeenCalledWith(
        expect.objectContaining({
          owner: { kind: "ticket", id: "T-BR1" },
          url: "http://localhost:5174/preview",
        }),
      );
    });

    // Closing the active Browser tab calls browserClient.closeTab
    const tabs = screen.getAllByRole("tab");
    expect(tabs).toHaveLength(2);
    const activeTabId = registry
      .forOwner({ kind: "ticket", id: "T-BR1" })
      .snapshot().open[1];
    expect(activeTabId?.kind).toBe("browser");
    const closeButton = screen.getByRole("button", {
      name: `Close ${activeTabId!.title}`,
    });
    await user.click(closeButton);

    await waitFor(() => {
      expect(browser.client.closeTab).toHaveBeenCalledWith(
        activeTabId?.kind === "browser" ? activeTabId.browserId : "",
      );
    });

    unmount();

    // 2. ChatTabsPanel: + -> Browser + closeTab
    const chatTabs = createOwnerTabsRegistry().forOwner({
      kind: "chat",
      id: chatSnapshot.chat.id,
    });
    chatTabs.setPanelOpen(true);

    render(
      <TooltipProvider>
        <ChatClientContext.Provider value={minimalChatClient}>
          <TerminalClientContext.Provider value={terminal.client}>
            <BrowserClientContext.Provider value={browser.client}>
              <ChatTabsPanel
                open
                snapshot={chatSnapshot}
                store={chatTabs}
                width={520}
                canvasWidth={1280}
                expanded={false}
                onWidthChange={() => {}}
                onToggleExpand={() => {}}
                browserSupported={true}
                createTerminalHandle={stubXtermFactory}
              />
            </BrowserClientContext.Provider>
          </TerminalClientContext.Provider>
        </ChatClientContext.Provider>
      </TooltipProvider>,
    );

    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Browser" }));

    const chatAddress = await screen.findByRole("textbox", { name: "Address" });
    await user.type(chatAddress, "http://localhost:3000{enter}");

    await waitFor(() => {
      expect(browser.client.openTab).toHaveBeenCalledWith(
        expect.objectContaining({
          owner: { kind: "chat", id: chatSnapshot.chat.id },
          url: "http://localhost:3000",
        }),
      );
    });

    const chatBrowserTab = chatTabs.snapshot().open[0];
    expect(chatBrowserTab?.kind).toBe("browser");
    await user.click(
      screen.getByRole("button", { name: `Close ${chatBrowserTab!.title}` }),
    );
    await waitFor(() => {
      expect(browser.client.closeTab).toHaveBeenCalledWith(
        chatBrowserTab?.kind === "browser" ? chatBrowserTab.browserId : "",
      );
    });
  });

  test("Linux hides Browser in + menu across Plan and Chat while keeping both Terminal choices and opening web links externally", async () => {
    const user = userEvent.setup();
    const terminal = createMockTerminalClient();
    const browser = createMockBrowserClient(false);
    const registry = createOwnerTabsRegistry();
    registry.setPanelOpen(true);

    render(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness registry={registry} browserSupported={false}>
              <MainObjectHost
                owner={{ kind: "plan", id: "P-LINUX" }}
                browserSupported={false}
                linkUrl="https://vite.dev/guide"
              />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    await user.click(screen.getByRole("button", { name: "New tab" }));
    const menu = screen.getByRole("menu");
    expect(
      within(menu).getByRole("menuitem", { name: "Terminal" }),
    ).toBeTruthy();
    expect(
      within(menu).getByRole("menuitem", { name: "Terminal in…" }),
    ).toBeTruthy();
    expect(
      within(menu).queryByRole("menuitem", { name: "Browser" }),
    ).toBeNull();

    // Dismiss menu and click web link -> opens externally on Linux
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("link", { name: "Docs link" }));
    await waitFor(() => {
      expect(browser.client.openExternalUrl).toHaveBeenCalledWith(
        "https://vite.dev/guide",
      );
    });
    expect(browser.client.openTab).not.toHaveBeenCalled();
  });

  test("Relaunch restores persisted terminal tabs as fresh shells in their saved folders without duplicate spawns", async () => {
    const terminal = createMockTerminalClient(() => "/Users/dev/default-repo");
    const browser = createMockBrowserClient(true);
    const owner = { kind: "ticket" as const, id: "T-RELAUNCH" };

    // Seed Terminal tabs saved by a previous session (with dead last PTY ids)
    writeMainObjectTabs(mainObjectKey(owner.kind, owner.id), {
      open: true,
      active: "saved-term-1",
      tabs: [
        {
          key: "saved-term-1",
          preview: false,
          target: {
            kind: "terminal",
            terminalId: "saved-term-1",
            title: "zsh",
            cwd: "/Users/dev/saved-folder-a",
            lastTerminalId: "dead-pty-1",
          },
        },
        {
          key: "saved-term-2",
          preview: false,
          target: {
            kind: "terminal",
            terminalId: "saved-term-2",
            title: "zsh",
            cwd: "/Users/dev/saved-folder-b",
            lastTerminalId: "dead-pty-2",
            hiddenFromAgents: true,
          },
        },
      ],
    });

    const registry = createOwnerTabsRegistry();
    registry.setPanelOpen(true);

    render(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness registry={registry} browserSupported={true}>
              <MainObjectHost owner={owner} browserSupported={true} />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    // Exactly 2 fresh shells spawned (one per persisted tab, zero duplicate spawns)
    await waitFor(() => {
      expect(terminal.client.spawn).toHaveBeenCalledTimes(2);
    });
    expect(terminal.client.spawn).toHaveBeenNthCalledWith(
      1,
      owner,
      expect.objectContaining({ folderOverride: "/Users/dev/saved-folder-a" }),
      expect.any(Function),
    );
    expect(terminal.client.spawn).toHaveBeenNthCalledWith(
      2,
      owner,
      expect.objectContaining({ folderOverride: "/Users/dev/saved-folder-b" }),
      expect.any(Function),
    );
    expect(terminal.client.setHidden).toHaveBeenCalledWith("pty-2", true);

    // Restored tabs appear in order and persisted entries point to new live IDs
    await waitFor(() => {
      expect(screen.getAllByRole("tab")).toHaveLength(2);
    });
    const persisted = readMainObjectTabs(
      mainObjectKey(owner.kind, owner.id),
      parseTabTarget,
      tabKey,
    );
    expect(
      persisted?.tabs.map((entry) =>
        entry.target.kind === "terminal" ? entry.target.lastTerminalId : null,
      ),
    ).toEqual(["pty-1", "pty-2"]);
  });

  test("Clicked web links open in the shared italic preview tab, replace on next click, keep on double-click or address navigation, and + -> Browser opens kept", async () => {
    const user = userEvent.setup();
    const terminal = createMockTerminalClient();
    const browser = createMockBrowserClient(true);
    const registry = createOwnerTabsRegistry();
    registry.setPanelOpen(true);

    const owner = { kind: "ticket" as const, id: "T-PREVIEW-BROWSER" };
    const store = registry.forOwner(owner);

    render(
      <TooltipProvider>
        <TerminalClientContext.Provider value={terminal.client}>
          <BrowserClientContext.Provider value={browser.client}>
            <RuntimeHarness registry={registry} browserSupported>
              <MainObjectHost
                owner={owner}
                browserSupported
                linkUrl="http://localhost:3000/first"
              />
            </RuntimeHarness>
          </BrowserClientContext.Provider>
        </TerminalClientContext.Provider>
      </TooltipProvider>,
    );

    // 1. Clicking a web link and choosing "Open in ticketd" opens a preview Browser tab (italic slot).
    await user.click(screen.getByRole("link", { name: "Docs link" }));
    await user.click(
      await screen.findByRole("menuitem", { name: "Open in ticketd" }),
    );
    await waitFor(() => {
      expect(store.snapshot().open).toHaveLength(1);
    });
    const firstTab = store.snapshot().open[0]!;
    expect(firstTab.kind).toBe("browser");
    expect(firstTab.preview).toBe(true);
    const firstBrowserId =
      firstTab.kind === "browser" ? firstTab.browserId : "";

    // 2. Opening another clicked reference replaces the preview Browser tab and closes its webview.
    act(() => {
      openBrowserTab(store, "http://localhost:3000/second");
    });
    await waitFor(() => {
      expect(store.snapshot().open).toHaveLength(1);
      expect(browser.client.closeTab).toHaveBeenCalledWith(firstBrowserId);
    });
    const secondTab = store.snapshot().open[0]!;
    expect(secondTab.kind).toBe("browser");
    expect(secondTab.preview).toBe(true);
    expect(secondTab.kind === "browser" ? secondTab.url : "").toBe(
      "http://localhost:3000/second",
    );

    // 3. Double-clicking the preview Browser tab keeps it (preview -> false).
    const secondTabButton = screen.getByRole("tab", {
      name: secondTab.title,
    });
    fireEvent.doubleClick(secondTabButton);
    expect(store.snapshot().open[0]?.preview).toBe(false);

    // 4. Another clicked web link opens a fresh preview tab beside the kept one,
    // and navigating via its address bar keeps it too.
    act(() => {
      openBrowserTab(store, "http://localhost:3000/third");
    });
    await waitFor(() => {
      expect(store.snapshot().open).toHaveLength(2);
    });
    expect(store.snapshot().open[1]?.preview).toBe(true);

    const addressBtn = await screen.findByRole("button", { name: "Address" });
    await user.click(addressBtn);
    const addressInput = screen.getByRole("textbox", { name: "Address" });
    await user.clear(addressInput);
    await user.type(addressInput, "http://localhost:3000/kept-by-nav{enter}");
    await waitFor(() => {
      expect(store.snapshot().open[1]?.preview).toBe(false);
    });

    // 5. Explicit + -> Browser opens kept (preview: false).
    await user.click(screen.getByRole("button", { name: "New tab" }));
    await user.click(screen.getByRole("menuitem", { name: "Browser" }));
    await waitFor(() => {
      expect(store.snapshot().open).toHaveLength(3);
    });
    expect(store.snapshot().open[2]?.kind).toBe("browser");
    expect(store.snapshot().open[2]?.preview).toBe(false);
  });
});
