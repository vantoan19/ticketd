// @vitest-environment jsdom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useSyncExternalStore } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { ChatClientContext, type ChatClient } from "@/features/chats/client";
import type { AgentBrowser } from "@/lib/api/agent-browsers";
import { createOwnerTabsRegistry, type OwnerTabs } from "../../owner-tabs";
import { StepBrowserLink } from "./AgentBrowserLinks";
import { AgentBrowserTab } from "./AgentBrowserTab";
import { browser, fakeClient } from "./fake-client";
import { agentBrowserTarget, placeAgentBrowsers } from "./placement";
import { AgentBrowserClientContext, WideTabsContext } from "./store";

const chats = [
  {
    id: "c1",
    title: "Check the rename fix",
    harness_id: "codex",
    harness_name: "Codex",
  },
  {
    id: "c2",
    title: "Why did 42 keep Oak?",
    harness_id: "claude-code",
    harness_name: "Claude Code",
  },
];
const chatClient = { listChats: async () => chats } as unknown as ChatClient;

const rename = browser();
const check = browser({ id: "b2", chat: "c2", purpose: "Check issue 42" });

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
});

function Host({ store }: { store: OwnerTabs }) {
  const { open } = useSyncExternalStore(store.subscribe, store.snapshot);
  const tab = open[0];
  return tab?.kind === "agent-browser" ? (
    <AgentBrowserTab key={tab.key} tab={tab} store={store} active />
  ) : null;
}

async function show(...first: AgentBrowser[]) {
  const desktop = fakeClient(first);
  const store = createOwnerTabsRegistry().forOwner({ kind: "chat", id: "c1" });
  store.open(agentBrowserTarget(rename, { id: "codex", name: "Codex" }));
  const requestChat = vi.fn();
  const toggle = vi.fn();
  render(
    <AgentBrowserClientContext value={desktop.client}>
      <ChatClientContext value={chatClient}>
        <ChatRequestsContext
          value={{ openRequest: null, chatRequest: null, requestChat }}
        >
          <WideTabsContext value={{ wide: false, toggle }}>
            <Host store={store} />
          </WideTabsContext>
        </ChatRequestsContext>
      </ChatClientContext>
    </AgentBrowserClientContext>,
  );
  await screen.findByRole("toolbar");
  return {
    ...desktop,
    store,
    requestChat,
    toggle,
    user: userEvent.setup(),
    change: (...list: AgentBrowser[]) =>
      act(async () => desktop.change(...list)),
  };
}

const panes = () =>
  screen.getAllByRole("region").filter((one) => one.dataset.browser);
const pane = (id: string) =>
  within(panes().find((one) => one.dataset.browser === id)!);
const ids = () => panes().map((one) => one.dataset.browser);

async function showBoth(...first: AgentBrowser[]) {
  const tab = await show(...first);
  await tab.user.click(
    screen.getByRole("button", { name: "Show both browsers" }),
  );
  await screen.findByRole("button", { name: "Why did 42 keep Oak?" });
  return tab;
}

describe("two browsers side by side", () => {
  it("offers both only while there are two, and says whose each one is", async () => {
    const tab = await show(rename);
    expect(screen.queryByRole("button", { name: /Show both/ })).toBeNull();
    await tab.change(rename, check);
    await tab.user.click(
      screen.getByRole("button", { name: "Show both browsers" }),
    );
    expect(tab.toggle).toHaveBeenCalledTimes(1);
    expect(ids()).toEqual(["b1", "b2"]);
    expect(panes()[1]!.getAttribute("aria-label")).toBe(
      "Claude Code’s browser",
    );
    await tab.user.click(
      pane("b2").getByRole("button", { name: "Why did 42 keep Oak?" }),
    );
    expect(tab.requestChat).toHaveBeenCalledWith({
      kind: "open",
      chatId: "c2",
      retention: "active",
    });

    // Going back from the other pane leaves the focus in this tab's own.
    await tab.user.click(pane("b2").getByRole("button", { name: "Show one" }));
    expect(ids()).toEqual(["b1"]);
    await vi.waitFor(() =>
      expect(document.activeElement?.getAttribute("aria-label")).toBe(
        "Show both browsers",
      ),
    );
    expect(tab.client.control).not.toHaveBeenCalled();
  });

  it("keeps each place: an ended one stays until its own Chat has a new one", async () => {
    const tab = await showBoth(rename, check);
    const ended = { ...rename, stage: { ended: "closed" as const } };
    await tab.change(ended, check);
    expect(ids()).toEqual(["b1", "b2"]);
    expect(pane("b1").getByRole("button", { name: "Close tab" })).toBeTruthy();

    const foreign = browser({ id: "b3", chat: "c3" });
    await tab.change(ended, check, foreign);
    expect(ids()).toEqual(["b1", "b2"]);

    const next = browser({ id: "b4" });
    await tab.change(ended, check, next);
    expect(ids()).toEqual(["b4", "b2"]);
    // And the tabs get no third one for it.
    placeAgentBrowsers(tab.store, [next], {
      harness: { id: "codex", name: "Codex" },
      mayOpen: true,
      panelShown: true,
      openPanel: () => {},
      all: [ended, check, next],
    });
    expect(tab.store.snapshot().open).toHaveLength(1);
    expect(tab.store.snapshot().open[0]).toHaveProperty(
      "pair.slots.0.id",
      "b4",
    );

    // Going back shows what took the place of the tab's own.
    await tab.user.click(pane("b4").getByRole("button", { name: "Show one" }));
    expect(ids()).toEqual(["b4"]);
  });

  it("comes to the front as it is when a step asks to show it", async () => {
    const tab = await showBoth(rename, check);
    const before = tab.store.snapshot().open[0];
    act(() => {
      tab.store.open(agentBrowserTarget(rename, { id: "", name: "Codex" }));
    });
    expect(tab.store.snapshot().open).toEqual([before]);

    // A tab that was closed is opened again with its harness's mark.
    const onOpen = vi.fn();
    render(
      <AgentBrowserClientContext value={tab.client}>
        <ChatClientContext value={chatClient}>
          <StepBrowserLink chatId="c1" harness="Codex" onOpen={onOpen} />
        </ChatClientContext>
      </AgentBrowserClientContext>,
    );
    const show = await screen.findByRole("button", { name: "Show browser" });
    await vi.waitFor(async () => {
      await tab.user.click(show);
      expect(onOpen.mock.lastCall![0]).toHaveProperty("harness.id", "codex");
    });
  });

  it("rests the pictures of the folded one and keeps its controls", async () => {
    const tab = await showBoth(rename, check);
    await vi.waitFor(() => expect(tab.client.watch).toHaveBeenCalledTimes(2));
    const viewer = tab.client.watch.mock.calls.find(
      ([asked]) => asked.id === "b2",
    )![0].viewer;

    await tab.user.click(pane("b1").getByRole("button", { name: "Enlarge" }));
    await vi.waitFor(() =>
      expect(tab.client.unwatch).toHaveBeenCalledWith(viewer),
    );
    expect(pane("b2").queryByRole("img")).toBeNull();
    expect(pane("b2").queryByRole("button", { name: /Oak/ })).toBeNull();
    for (const name of ["Pause", "Take over", "Stop"])
      expect(pane("b2").getByRole("button", { name })).toBeTruthy();

    // Nobody holds a page that they can't see.
    await tab.user.click(pane("b2").getByRole("button", { name: "Take over" }));
    expect(pane("b2").getByRole("img")).toBeTruthy();
    expect(pane("b1").queryByRole("img")).toBeNull();
  });

  it("sends keys to the page that has the focus and to no other", async () => {
    const tab = await showBoth(rename, check);
    await tab.change(
      { ...rename, holder: "person" },
      { ...check, holder: "person" },
    );
    await tab.user.click(pane("b2").getByRole("textbox"));
    await tab.user.keyboard("a{Tab}");
    expect(tab.client.input.mock.calls.length).toBeGreaterThan(0);
    expect(new Set(tab.client.input.mock.calls.map(([id]) => id))).toEqual(
      new Set(["b2"]),
    );
  });

  it("hands the focus of a button that went away to its neighbour", async () => {
    const tab = await showBoth(rename, check);
    const focused = () => document.activeElement?.textContent;
    pane("b1").getByRole("button", { name: "Pause" }).focus();
    await tab.change({ ...rename, holder: "nobody" }, check);
    expect(focused()).toBe("Resume");

    pane("b1").getByRole("button", { name: "Take over" }).focus();
    await tab.change({ ...rename, holder: "person", live: false }, check);
    expect(focused()).toBe("Hand back");

    pane("b1").getByRole("button", { name: "Stop" }).focus();
    await tab.change({ ...rename, stage: { ended: "stopped" } }, check);
    expect(panes()[0]!.contains(document.activeElement)).toBe(true);
    expect(document.activeElement).not.toBe(document.body);
  });

  it("says in its place that a pane failed, and leaves the other alone", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const tab = await showBoth(rename, check);
    await tab.change(rename, { ...check, purpose: {} as string });
    expect(screen.getByRole("alert").textContent).toContain(
      "This browser can’t be shown",
    );
    expect(ids()).toEqual(["b1"]);
    await tab.user.click(
      within(screen.getByRole("alert")).getByRole("button", { name: "Stop" }),
    );
    expect(tab.client.control).toHaveBeenCalledWith("b2", "stop");
  });
});

describe("a step that used the browser", () => {
  it("shows this Chat’s browser, and offers none once it has ended", async () => {
    const other = browser({ id: "b2", chat: "c2" });
    const desktop = fakeClient([other, rename]);
    const onOpen = vi.fn();
    render(
      <AgentBrowserClientContext value={desktop.client}>
        <StepBrowserLink chatId="c1" harness="Codex" onOpen={onOpen} />
      </AgentBrowserClientContext>,
    );
    const link = await screen.findByRole("button", { name: "Show browser" });
    await userEvent.click(link);
    expect(onOpen).toHaveBeenCalledWith(
      agentBrowserTarget(rename, { id: "", name: "Codex" }),
      link,
    );
    await act(async () =>
      desktop.change(other, { ...rename, stage: { ended: "closed" } }),
    );
    expect(screen.queryByRole("button", { name: "Show browser" })).toBeNull();
  });
});
