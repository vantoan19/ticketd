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
    const addBtn = within(panel).getByRole("button", { name: "New tab" });
    expect(addBtn.hasAttribute("disabled")).toBe(true);
    expect(
      within(panel).getByRole("button", { name: "Expand Tabs panel" }),
    ).toBeTruthy();
  });

  test("applies v4 preview & length-bucket classes and static close buttons", () => {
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
    expect(triggers).toHaveLength(3);
    expect(triggers[0]?.getAttribute("aria-selected")).toBe("false");
    expect(triggers[1]?.getAttribute("aria-selected")).toBe("true");

    const rows = tablist.querySelectorAll(".tabs-tab");
    expect(rows[0]?.classList.contains("tabs-tab-mid")).toBe(false);
    expect(rows[0]?.classList.contains("tabs-tab-long")).toBe(false);
    expect(rows[0]?.classList.contains("preview")).toBe(false);

    expect(rows[1]?.classList.contains("tabs-tab-mid")).toBe(true);
    expect(rows[1]?.classList.contains("tabs-tab-long")).toBe(false);
    expect(rows[1]?.classList.contains("preview")).toBe(true);
    expect(rows[1]?.classList.contains("on")).toBe(true);

    expect(rows[2]?.classList.contains("tabs-tab-long")).toBe(true);

    expect(
      within(tablist).getByRole("button", { name: "Close main.ts" }),
    ).toBeTruthy();
    expect(
      within(tablist).getByRole("button", { name: "Close route-map.ts" }),
    ).toBeTruthy();
    expect(screen.getByRole("tabpanel")).toBeTruthy();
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
      name: "Resize Tabs panel",
    });
    expect(separator.getAttribute("aria-valuemin")).toBe("410");
    expect(separator.getAttribute("aria-valuemax")).toBe("820"); // 1300 - 480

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
    fireEvent.pointerMove(window, { clientX: 640, pointerId: 1 });
    expect(onResizeWidth).toHaveBeenLastCalledWith(580);
    fireEvent.pointerUp(window, { clientX: 640, pointerId: 1 });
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

    const expandBtn = screen.getByRole("button", { name: "Expand Tabs panel" });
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
    expect(
      screen.queryByRole("separator", { name: "Resize Tabs panel" }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "Restore Tabs panel" }),
    ).toBeTruthy();
  });
});
