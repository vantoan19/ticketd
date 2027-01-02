// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, test, vi } from "vitest";
import { ChatSummaryListContext } from "@/features/chats/chat-contexts";
import { ChatClientContext } from "@/features/chats/client";
import { chatState, createMockChatClient } from "@/features/chats/mock-client";
import { openChatTab } from "@/features/chats/chat-tab";
import { useChatTabs } from "./chat-tab-items";
import { createOwnerTabsRegistry } from "./owner-tabs";
import { TabsPanel, type TabsPanelItem } from "@/features/tabs/TabsPanel";
import { TABS_PANEL_WIDTH_STORAGE_KEY } from "@/features/tabs/tabs-storage";

afterEach(() => {
  cleanup();
  localStorage.clear();
  vi.restoreAllMocks();
});

const shortTab: TabsPanelItem = {
  key: "short",
  title: "main.ts",
  preview: false,
};
const midTab: TabsPanelItem = {
  key: "mid",
  title: "route-map.ts", // 12 chars -> >=10 mid
  preview: true,
};
const longTab: TabsPanelItem = {
  key: "long",
  title: "rate-limiter-config.ts", // 22 chars -> >=13 long
  preview: false,
};

test("a board's Chat tab names the current Agent on hover", async () => {
  const chat = chatState({
    id: "c1",
    title: "Checkout",
    agent_name: "Reviewer",
    harness: { id: "claude-code", name: "Claude Code" },
  });
  const client = createMockChatClient({ chats: [{ chat }] });
  const activeChats = await client.listChats("active");
  const owner = { kind: "board", id: "b1" } as const;
  const store = createOwnerTabsRegistry().forOwner(owner);
  openChatTab(store, chat.id, chat.title);
  const { open, active } = store.snapshot();

  function BoardChatTabs() {
    const { tabItem } = useChatTabs(owner, store);
    return (
      <TabsPanel
        open
        tabs={open.map((tab) => ({ ...tab, ...tabItem(tab) }))}
        activeKey={active}
        width={520}
        canvasWidth={1300}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      />
    );
  }

  render(
    <ChatClientContext value={client}>
      <ChatSummaryListContext
        value={{
          summaries: { active: activeChats, archived: [] },
          error: null,
          retry: () => {},
        }}
      >
        <BoardChatTabs />
      </ChatSummaryListContext>
    </ChatClientContext>,
  );
  await userEvent.setup().hover(screen.getByRole("tab", { name: "Checkout" }));
  const tooltip = await screen.findByRole("tooltip", {}, { timeout: 1500 });
  expect(tooltip.textContent).toContain("Reviewer");
});

describe("TabsPanel shell, geometry & interactions", () => {
  test("renders nothing when closed and shows 'No tabs yet' with + and Expand when empty", () => {
    const { rerender } = render(
      <TabsPanel
        open={false}
        tabs={[shortTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1300}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );
    expect(screen.queryByRole("complementary", { name: "Tabs" })).toBeNull();

    rerender(
      <TabsPanel
        open
        tabs={[]}
        activeKey={null}
        width={520}
        canvasWidth={1300}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      />,
    );

    const panel = screen.getByRole("complementary", { name: "Tabs" });
    expect(panel.style.getPropertyValue("--tabs-panel-width")).toBe("520px");
    expect(within(panel).getByText("No tabs yet")).toBeTruthy();
    expect(panel.querySelector('[data-slot="kbd"]')).toBeTruthy();
    expect(within(panel).getByText("opens a Terminal")).toBeTruthy();
    const addBtn = within(panel).getByRole("button", { name: "New tab" });
    expect(addBtn.hasAttribute("disabled")).toBe(true);
    expect(addBtn.getAttribute("data-size")).toBe("icon-compact");
    const expandBtn = within(panel).getByRole("button", {
      name: "Expand Tabs",
    });
    expect(expandBtn.getAttribute("data-size")).toBe("icon-compact");
  });

  test("applies v4 preview & length-bucket classes, roving tabIndex, and close buttons", () => {
    render(
      <TabsPanel
        open
        tabs={[shortTab, midTab, longTab]}
        activeKey={midTab.key}
        width={520}
        canvasWidth={1400}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      >
        <div>Preview body</div>
      </TabsPanel>,
    );

    const tablist = screen.getByRole("tablist", { name: "Tabs" });
    const triggers = within(tablist).getAllByRole("tab");
    const panelBody = screen.getByRole("tabpanel");
    expect(triggers).toHaveLength(3);
    expect(triggers[0]?.getAttribute("aria-selected")).toBe("false");
    expect(triggers[0]?.tabIndex).toBe(-1);
    expect(triggers[0]?.getAttribute("aria-controls")).toBe(panelBody.id);
    expect(triggers[1]?.getAttribute("aria-selected")).toBe("true");
    expect(triggers[1]?.tabIndex).toBe(0);
    expect(triggers[1]?.getAttribute("aria-controls")).toBe(panelBody.id);
    expect(triggers[2]?.getAttribute("aria-controls")).toBe(panelBody.id);
    expect(
      within(tablist).getAllByRole("tab", { description: "Preview tab" }),
    ).toEqual([triggers[1]]);

    const rows = tablist.querySelectorAll(".tabs-tab");
    expect(rows[0]?.classList.contains("tabs-tab-mid")).toBe(false);
    expect(rows[0]?.classList.contains("tabs-tab-long")).toBe(false);
    expect(rows[0]?.classList.contains("preview")).toBe(false);

    expect(rows[1]?.classList.contains("tabs-tab-mid")).toBe(true);
    expect(rows[1]?.classList.contains("tabs-tab-long")).toBe(false);
    expect(rows[1]?.classList.contains("preview")).toBe(true);
    expect(rows[1]?.classList.contains("on")).toBe(true);

    expect(rows[2]?.classList.contains("tabs-tab-long")).toBe(true);

    const inactiveClose = within(tablist).getByRole("button", {
      name: "Close main.ts",
    });
    const activeClose = within(tablist).getByRole("button", {
      name: "Close route-map.ts",
    });
    expect(inactiveClose.tabIndex).toBe(-1);
    expect(activeClose.tabIndex).toBe(0);
  });

  test("supports keyboard arrow/Home/End auto-select, Delete close, and omits inapplicable context menu items", async () => {
    const onSelectTab = vi.fn();
    const onCloseTab = vi.fn();
    const onCloseOtherTabs = vi.fn();
    const onCloseTabsToRight = vi.fn();
    const { rerender } = render(
      <TabsPanel
        open
        tabs={[shortTab, midTab, longTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1400}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={onSelectTab}
        onCloseTab={onCloseTab}
        onCloseOtherTabs={onCloseOtherTabs}
        onCloseTabsToRight={onCloseTabsToRight}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );

    const triggers = screen.getAllByRole("tab");
    triggers[0]!.focus();
    fireEvent.keyDown(triggers[0]!, { key: "ArrowRight" });
    expect(onSelectTab).toHaveBeenLastCalledWith(midTab.key);
    expect(document.activeElement).toBe(triggers[1]);

    fireEvent.keyDown(triggers[1]!, { key: "End" });
    expect(onSelectTab).toHaveBeenLastCalledWith(longTab.key);
    expect(document.activeElement).toBe(triggers[2]);

    fireEvent.keyDown(triggers[2]!, { key: "Home" });
    expect(document.activeElement).toBe(triggers[0]);

    fireEvent.keyDown(triggers[0]!, { key: "Delete" });
    expect(onCloseTab).toHaveBeenCalledWith(shortTab.key);

    // Right-clicking inactive last tab shows row Context Ring and omits Close tabs to the right
    fireEvent.contextMenu(triggers[2]!);
    const lastMenu = await screen.findByRole("menu", {
      name: "rate-limiter-config.ts actions",
    });
    expect(
      triggers[2]!.closest(".tabs-tab")?.getAttribute("data-ctx-target"),
    ).toBe("row");
    expect(
      within(lastMenu).getByRole("menuitem", { name: "Close other tabs" }),
    ).toBeTruthy();
    expect(
      within(lastMenu).queryByRole("menuitem", {
        name: "Close tabs to the right",
      }),
    ).toBeNull();
    fireEvent.keyDown(lastMenu, { key: "Escape" });

    // Single tab omits both Close other tabs and Close tabs to the right
    rerender(
      <TabsPanel
        open
        tabs={[shortTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1400}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={onSelectTab}
        onCloseTab={onCloseTab}
        onCloseOtherTabs={onCloseOtherTabs}
        onCloseTabsToRight={onCloseTabsToRight}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );
    fireEvent.contextMenu(screen.getByRole("tab", { name: "main.ts" }));
    const soloMenu = await screen.findByRole("menu", {
      name: "main.ts actions",
    });
    expect(
      within(soloMenu).getByRole("menuitem", { name: "Close tab" }),
    ).toBeTruthy();
    expect(
      within(soloMenu).queryByRole("menuitem", { name: "Close other tabs" }),
    ).toBeNull();
    expect(
      within(soloMenu).queryByRole("menuitem", {
        name: "Close tabs to the right",
      }),
    ).toBeNull();
  });

  test("keeps a preview tab on double-click, fast tap (<360ms), Enter key, or context menu Keep", async () => {
    const user = userEvent.setup();
    const onKeepTab = vi.fn();
    const onSelectTab = vi.fn();
    render(
      <TabsPanel
        open
        tabs={[shortTab, midTab]}
        activeKey={midTab.key}
        width={520}
        canvasWidth={1400}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={onSelectTab}
        onKeepTab={onKeepTab}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );

    const previewTab = screen.getByRole("tab", { name: "route-map.ts" });
    fireEvent.doubleClick(previewTab);
    expect(onKeepTab).toHaveBeenCalledTimes(1);
    expect(onKeepTab).toHaveBeenCalledWith(midTab.key);

    // Two clicks within 360ms (even if host fires single clicks without dblclick)
    const nowSpy = vi.spyOn(performance, "now");
    nowSpy.mockReturnValueOnce(1000);
    fireEvent.click(previewTab);
    nowSpy.mockReturnValueOnce(1250);
    fireEvent.click(previewTab);
    expect(onKeepTab).toHaveBeenCalledTimes(2);

    // Pressing Enter while focused on a preview tab promotes it
    previewTab.focus();
    fireEvent.keyDown(previewTab, { key: "Enter" });
    expect(onKeepTab).toHaveBeenCalledTimes(3);

    // Right-click menu offers Keep tab -> Close -> Close others -> Close to the right
    fireEvent.contextMenu(previewTab);
    const menu = await screen.findByRole("menu", {
      name: "route-map.ts actions",
    });
    await user.click(within(menu).getByRole("menuitem", { name: "Keep tab" }));
    expect(onKeepTab).toHaveBeenCalledTimes(4);
  });

  test("resizes via pointer drag and keyboard arrows and remembers width in localStorage", () => {
    const onResizeWidth = vi.fn();
    const onResizeCommit = vi.fn();
    render(
      <TabsPanel
        open
        tabs={[shortTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1300}
        expanded={false}
        onToggleExpand={() => {}}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={onResizeWidth}
        onResizeCommit={onResizeCommit}
      >
        <div>Body</div>
      </TabsPanel>,
    );

    const separator = screen.getByRole("separator", {
      name: "Resize Tabs",
    });
    expect(separator.getAttribute("aria-valuemin")).toBe("410");
    expect(separator.getAttribute("aria-valuemax")).toBe("820"); // 1300 - 480
    expect(separator.getAttribute("aria-valuetext")).toBe("520 pixels");

    // Keyboard: ArrowLeft widens by 10, Shift+ArrowLeft widens by 40
    fireEvent.keyDown(separator, { key: "ArrowLeft" });
    expect(onResizeWidth).toHaveBeenLastCalledWith(530);
    expect(onResizeCommit).toHaveBeenLastCalledWith(530);
    expect(localStorage.getItem(TABS_PANEL_WIDTH_STORAGE_KEY)).toBe("530");

    fireEvent.keyDown(separator, { key: "ArrowRight", shiftKey: true });
    expect(onResizeWidth).toHaveBeenLastCalledWith(480);

    fireEvent.keyDown(separator, { key: "Home" });
    expect(onResizeWidth).toHaveBeenLastCalledWith(410);

    fireEvent.keyDown(separator, { key: "End" });
    expect(onResizeWidth).toHaveBeenLastCalledWith(820);

    // Pointer drag: moving left by 60px widens from 520 to 580
    fireEvent.pointerDown(separator, { clientX: 700, pointerId: 1 });
    expect(separator.getAttribute("data-dragging")).toBe("true");
    expect(document.documentElement.classList.contains("tabs-resizing")).toBe(
      true,
    );
    fireEvent.pointerMove(window, { clientX: 640, pointerId: 1 });
    expect(onResizeWidth).toHaveBeenLastCalledWith(580);
    fireEvent.pointerUp(window, { clientX: 640, pointerId: 1 });
    expect(separator.hasAttribute("data-dragging")).toBe(false);
    expect(document.documentElement.classList.contains("tabs-resizing")).toBe(
      false,
    );
    expect(onResizeCommit).toHaveBeenLastCalledWith(580);
    expect(localStorage.getItem(TABS_PANEL_WIDTH_STORAGE_KEY)).toBe("580");
  });

  test("toggles Expand/Restore and marks overflow masks when tab strip overflows", () => {
    const onToggleExpand = vi.fn();
    const { rerender } = render(
      <TabsPanel
        open
        tabs={[shortTab, midTab, longTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1300}
        expanded={false}
        onToggleExpand={onToggleExpand}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );

    const strip = screen.getByRole("tablist", { name: "Tabs" });
    Object.defineProperty(strip, "scrollWidth", {
      configurable: true,
      value: 700,
    });
    Object.defineProperty(strip, "clientWidth", {
      configurable: true,
      value: 320,
    });
    Object.defineProperty(strip, "scrollLeft", {
      configurable: true,
      value: 40,
    });
    fireEvent.scroll(strip);
    expect(strip.classList.contains("overflow-start")).toBe(true);
    expect(strip.classList.contains("overflow-end")).toBe(true);

    const expandBtn = screen.getByRole("button", { name: "Expand Tabs" });
    fireEvent.click(expandBtn);
    expect(onToggleExpand).toHaveBeenCalledTimes(1);

    rerender(
      <TabsPanel
        open
        tabs={[shortTab, midTab, longTab]}
        activeKey={shortTab.key}
        width={520}
        canvasWidth={1300}
        expanded
        onToggleExpand={onToggleExpand}
        onSelectTab={() => {}}
        onCloseTab={() => {}}
        onResizeWidth={() => {}}
      >
        <div>Body</div>
      </TabsPanel>,
    );
    const panel = screen.getByRole("complementary", { name: "Tabs" });
    expect(panel.hasAttribute("data-expanded")).toBe(true);
    expect(screen.queryByRole("separator", { name: "Resize Tabs" })).toBeNull();
    expect(screen.getByRole("button", { name: "Restore layout" })).toBeTruthy();
  });
});
