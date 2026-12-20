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
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import {
  ChatFeatureContext,
  NO_CHAT_OVERVIEW,
} from "@/features/chats/use-chats";
import { PlanNavigation } from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  BrowserClientContext,
  type BrowserClient,
  type BrowserEvent,
  type BrowserTabInfo,
} from "@/lib/api/browser";
import {
  ScratchBrowserClientContext,
  type ScratchBrowserClient,
  type ScratchMoveRequest,
} from "@/lib/api/scratch-browser";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { setPreference } from "@/lib/preferences";
import { TestReads } from "@/lib/workspace-reads/testing";
import { MainObjectTabsProvider } from "../MainObjectTabsProvider";
import { createOwnerTabsRegistry } from "../owner-tabs";
import { AppWebLinkProvider } from "./AppWebLinkProvider";
import { ScratchBrowserApp } from "./ScratchBrowserApp";
import { ScratchMoveHost } from "./ScratchMoveHost";

const bridge = vi.hoisted(() => ({
  invoke: vi.fn(async (command: string) => {
    if (command === "browser_is_supported") return true;
    return undefined;
  }),
  convertFileSrc: (path: string, protocol: string) => `${protocol}://${path}`,
}));
vi.mock("@tauri-apps/api/core", () => bridge);
vi.mock("mermaid", () => ({
  default: {
    initialize: vi.fn(),
    render: vi.fn(async () => ({ svg: "<svg></svg>" })),
  },
}));

const LABEL = "scratch-browser-7";

function fakeScratchClient() {
  let handler: ((request: ScratchMoveRequest) => void) | undefined;
  const client: ScratchBrowserClient = {
    open: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
    requestMove: vi.fn(async () => {}),
    onMoveRequested: vi.fn(async (next) => {
      handler = next;
      return () => {
        handler = undefined;
      };
    }),
  };
  return {
    client,
    ask: (request: ScratchMoveRequest) => handler?.(request),
    listening: () => handler !== undefined,
  };
}

function fakeBrowserClient(): BrowserClient {
  const info = (url: string): BrowserTabInfo => ({
    tabId: LABEL,
    webviewLabel: `browser-tab-${LABEL}`,
    owner: { kind: "scratch", id: LABEL },
    url,
    title: "",
    loading: false,
    visible: true,
    canGoBack: false,
    canGoForward: false,
  });
  return {
    isSupported: vi.fn(async () => true),
    openTab: vi.fn(async (params) => info(params.url)),
    navigate: vi.fn(async (_tabId, url) => info(url)),
    goBack: vi.fn(async () => {}),
    goForward: vi.fn(async () => {}),
    reload: vi.fn(async () => {}),
    stop: vi.fn(async () => {}),
    setBounds: vi.fn(async () => {}),
    setVisible: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({ status: "unsupported" as const })),
    closeTab: vi.fn(async () => {}),
    closeOwnerTabs: vi.fn(async () => 0),
    openUnsolicitedPopup: vi.fn(async () => null),
    clearBrowsingData: vi.fn(async () => {}),
    openExternalUrl: vi.fn(async () => {}),
    answerPermission: vi.fn(async () => {}),
    answerExternalApp: vi.fn(async () => {}),
    listSiteDecisions: vi.fn(async () => []),
    removeSiteDecision: vi.fn(async () => {}),
    listenEvents: vi.fn(async () => () => {}),
  };
}

beforeEach(() => {
  localStorage.clear();
  bridge.invoke.mockClear();
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("links outside a Chat, ticket or Plan", () => {
  test("ask where to open, and open in ticketd means a scratch window", async () => {
    const scratch = fakeScratchClient();
    render(
      <ScratchBrowserClientContext value={scratch.client}>
        <AppWebLinkProvider>
          <MarkdownDocument source="Read [the spec](https://example.org/spec)." />
        </AppWebLinkProvider>
      </ScratchBrowserClientContext>,
    );

    fireEvent.click(screen.getByRole("link", { name: "the spec" }));
    const menu = await screen.findByRole("menu", { name: "Open example.org" });
    fireEvent.click(
      within(menu).getByRole("menuitem", { name: "Open in ticketd" }),
    );
    await waitFor(() =>
      expect(scratch.client.open).toHaveBeenCalledWith(
        "https://example.org/spec",
      ),
    );
  });

  test("the Open links preference and ⌘-click still decide", async () => {
    const scratch = fakeScratchClient();
    render(
      <ScratchBrowserClientContext value={scratch.client}>
        <AppWebLinkProvider>
          <MarkdownDocument source="Read [the spec](https://example.org/spec)." />
        </AppWebLinkProvider>
      </ScratchBrowserClientContext>,
    );
    const link = screen.getByRole("link", { name: "the spec" });

    setPreference("browserOpenLinks", "in-app");
    fireEvent.click(link);
    await waitFor(() => expect(scratch.client.open).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("menu")).toBeNull();

    fireEvent.click(link, { metaKey: true });
    await waitFor(() =>
      expect(bridge.invoke).toHaveBeenCalledWith("browser_open_external_url", {
        url: "https://example.org/spec",
      }),
    );
    expect(scratch.client.open).toHaveBeenCalledTimes(1);
  });
});

describe("scratch Browser window", () => {
  test("shows the Browser toolbar and a Move action that asks the main window", async () => {
    const scratch = fakeScratchClient();
    const browser = fakeBrowserClient();
    render(
      <BrowserClientContext value={browser}>
        <ScratchBrowserClientContext value={scratch.client}>
          <ScratchBrowserApp
            windowLabel={LABEL}
            initialUrl="https://example.org/spec"
          />
        </ScratchBrowserClientContext>
      </BrowserClientContext>,
    );

    expect(
      screen.getByRole("toolbar", { name: "Browser navigation" }),
    ).toBeTruthy();
    await waitFor(() =>
      expect(browser.openTab).toHaveBeenCalledWith(
        expect.objectContaining({
          owner: { kind: "scratch", id: LABEL },
          tabId: LABEL,
          url: "https://example.org/spec",
        }),
      ),
    );
    const move = screen.getByRole("button", {
      name: "Move to Chat, ticket or Plan…",
    });
    fireEvent.click(move);
    expect(scratch.client.requestMove).toHaveBeenCalledWith({
      url: "https://example.org/spec",
      windowLabel: LABEL,
    });
  });
});

describe("site requests in a scratch window", () => {
  test("show the permission bar for the window's page and answer it", async () => {
    const scratch = fakeScratchClient();
    const browser = fakeBrowserClient();
    let emit: ((event: BrowserEvent) => void) | undefined;
    browser.listenEvents = vi.fn(async (handler) => {
      emit = handler;
      return () => {};
    });
    render(
      <BrowserClientContext value={browser}>
        <ScratchBrowserClientContext value={scratch.client}>
          <ScratchBrowserApp
            windowLabel={LABEL}
            initialUrl="https://meet.google.com/"
          />
        </ScratchBrowserClientContext>
      </BrowserClientContext>,
    );
    await waitFor(() => expect(emit).toBeDefined());
    act(() =>
      emit?.({
        kind: "permission-requested",
        tabId: LABEL,
        owner: { kind: "scratch", id: LABEL },
        requestId: "r1",
        origin: "https://meet.google.com",
        permissions: ["camera", "microphone"],
      }),
    );
    expect(
      screen.getByText(/wants to use your camera and microphone/),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Allow" }));
    expect(browser.answerPermission).toHaveBeenCalledWith("r1", true);
  });
});

describe("moving a scratch page", () => {
  function setup() {
    const scratch = fakeScratchClient();
    const registry = createOwnerTabsRegistry();
    const requestChat = vi.fn();
    const openTicket = vi.fn();
    const openPlan = vi.fn();
    const chatClient = createMockChatClient({
      chats: [{ chat: chatState({ id: "chat-1", title: "Fix the cache" }) }],
      records: [
        {
          kind: "ticket",
          id: "ticket-1",
          reference: "T-AB12",
          title: "Slow search",
          status: "in-progress",
        },
        { kind: "plan", id: "plan-1", title: "Q3 launch" },
        { kind: "document", id: "doc-1", title: "Slow notes" },
      ],
    });
    render(
      <TestReads>
        <ScratchBrowserClientContext value={scratch.client}>
          <ChatClientContext value={chatClient}>
            <ChatFeatureContext
              value={{
                overview: NO_CHAT_OVERVIEW,
                revision: 0,
                openRequest: null,
                chatRequest: null,
                requestChat,
              }}
            >
              <MainObjectTabsProvider registry={registry}>
                <TicketNavigation value={openTicket}>
                  <PlanNavigation value={openPlan}>
                    <ScratchMoveHost />
                  </PlanNavigation>
                </TicketNavigation>
              </MainObjectTabsProvider>
            </ChatFeatureContext>
          </ChatClientContext>
        </ScratchBrowserClientContext>
      </TestReads>,
    );
    return { scratch, registry, requestChat, openTicket, openPlan };
  }
  const request = { url: "https://example.org/spec", windowLabel: LABEL };

  test("stays closed until a scratch window asks, and offers Chats, tickets and Plans only", async () => {
    const { scratch } = setup();
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(scratch.listening()).toBe(true));
    scratch.ask(request);

    const dialog = await screen.findByRole("dialog", {
      name: "Move to Chat, ticket or Plan",
    });
    expect(await within(dialog).findByText("Fix the cache")).toBeTruthy();
    expect(within(dialog).getByText("Slow search")).toBeTruthy();
    expect(within(dialog).getByText("Q3 launch")).toBeTruthy();
    expect(within(dialog).queryByText("Slow notes")).toBeNull();
  });

  test("picking a ticket opens the page as a Browser tab there, shows the ticket and closes the scratch window", async () => {
    const { scratch, registry, openTicket, requestChat } = setup();
    await waitFor(() => expect(scratch.listening()).toBe(true));
    scratch.ask(request);

    fireEvent.click(await screen.findByRole("option", { name: /Slow search/ }));

    const tabs = registry.forOwner({ kind: "ticket", id: "T-AB12" }).snapshot();
    expect(tabs.open).toHaveLength(1);
    expect(tabs.open[0]).toMatchObject({
      kind: "browser",
      url: "https://example.org/spec",
      preview: false,
    });
    expect(openTicket).toHaveBeenCalledWith("T-AB12");
    expect(requestChat).not.toHaveBeenCalled();
    expect(scratch.client.close).toHaveBeenCalledWith(LABEL);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  test("picking a Chat or a Plan opens the page in that object only", async () => {
    const { scratch, registry, requestChat, openPlan } = setup();
    await waitFor(() => expect(scratch.listening()).toBe(true));

    scratch.ask(request);
    fireEvent.click(
      await screen.findByRole("option", { name: /Fix the cache/ }),
    );
    expect(
      registry.forOwner({ kind: "chat", id: "chat-1" }).snapshot().open,
    ).toMatchObject([{ kind: "browser", url: request.url }]);
    expect(requestChat).toHaveBeenCalledWith({
      kind: "open",
      chatId: "chat-1",
      retention: "active",
    });
    expect(
      registry.forOwner({ kind: "plan", id: "plan-1" }).snapshot().open,
    ).toHaveLength(0);

    scratch.ask(request);
    fireEvent.click(await screen.findByRole("option", { name: /Q3 launch/ }));
    expect(
      registry.forOwner({ kind: "plan", id: "plan-1" }).snapshot().open,
    ).toMatchObject([{ kind: "browser", url: request.url }]);
    expect(openPlan).toHaveBeenCalledWith("plan-1");
    expect(
      registry.forOwner({ kind: "chat", id: "chat-1" }).snapshot().open,
    ).toHaveLength(1);
  });

  test("cancelling adds no tab anywhere and keeps the scratch window", async () => {
    const { scratch, registry } = setup();
    await waitFor(() => expect(scratch.listening()).toBe(true));
    scratch.ask(request);
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(scratch.client.close).not.toHaveBeenCalled();
    expect(
      registry.forOwner({ kind: "ticket", id: "T-AB12" }).snapshot().open,
    ).toHaveLength(0);
    expect(
      registry.forOwner({ kind: "chat", id: "chat-1" }).snapshot().open,
    ).toHaveLength(0);
  });
});
