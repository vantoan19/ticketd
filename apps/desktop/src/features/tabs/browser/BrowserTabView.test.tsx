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
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import type {
  BrowserClient,
  BrowserEvent,
  BrowserTabInfo,
  MainObjectOwner,
} from "@/lib/api/browser";
import { BrowserTabView } from "./BrowserTabView";

vi.mock("@tauri-apps/plugin-opener", () => ({
  revealItemInDir: vi.fn(),
}));

const OWNER: MainObjectOwner = { kind: "chat", id: "chat-42" };

function mockRect(
  left: number,
  top: number,
  width: number,
  height: number,
): DOMRect {
  return {
    left,
    top,
    right: left + width,
    bottom: top + height,
    width,
    height,
    x: left,
    y: top,
    toJSON() {
      return {};
    },
  } as DOMRect;
}

function createMockBrowserClient() {
  const listeners = new Set<(event: BrowserEvent) => void>();

  const makeTabInfo = (
    overrides: Partial<BrowserTabInfo> = {},
  ): BrowserTabInfo => ({
    tabId: "browser-1",
    webviewLabel: "browser-tab-browser-1",
    owner: OWNER,
    url: "http://localhost:5174/tickets",
    title: "ticketd web",
    loading: false,
    visible: true,
    canGoBack: false,
    canGoForward: false,
    ...overrides,
  });

  const client: BrowserClient = {
    isSupported: vi.fn(async () => true),
    openTab: vi.fn(async (params) =>
      makeTabInfo({
        tabId: params.tabId,
        owner: params.owner,
        url: params.url,
        visible: params.visible,
        loading: true,
      }),
    ),
    navigate: vi.fn(async (tabId, rawUrl) => {
      const normalized = rawUrl.includes("://")
        ? rawUrl
        : rawUrl.startsWith("localhost")
          ? `http://${rawUrl}`
          : `https://${rawUrl}`;
      return makeTabInfo({
        tabId,
        url: normalized,
        loading: true,
        canGoBack: true,
      });
    }),
    goBack: vi.fn(async () => {}),
    goForward: vi.fn(async () => {}),
    reload: vi.fn(async () => {}),
    stop: vi.fn(async () => {}),
    setBounds: vi.fn(async () => {}),
    setVisible: vi.fn(async () => {}),
    captureScreenshot: vi.fn(async () => ({
      status: "captured" as const,
      dataUrl: "data:image/png;base64,SHOT",
      width: 500,
      height: 600,
    })),
    closeTab: vi.fn(async () => {}),
    closeOwnerTabs: vi.fn(async () => 1),
    openUnsolicitedPopup: vi.fn(async () => "https://pay.example.com/checkout"),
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

  const emit = (event: BrowserEvent) => {
    act(() => {
      for (const listener of listeners) {
        listener(event);
      }
    });
  };

  return { client, emit };
}

function createManualFrames() {
  let nextId = 1;
  const pending = new Map<number, () => void>();
  return {
    scheduleFrame: (callback: () => void) => {
      const id = nextId++;
      pending.set(id, callback);
      return id;
    },
    cancelFrame: (id: number) => {
      pending.delete(id);
    },
    flushAll: () => {
      act(() => {
        const callbacks = Array.from(pending.values());
        pending.clear();
        for (const callback of callbacks) callback();
      });
    },
  };
}

class FakeResizeObserver {
  static instances: FakeResizeObserver[] = [];
  callback: ResizeObserverCallback;
  targets: Element[] = [];

  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    FakeResizeObserver.instances.push(this);
  }

  observe(target: Element) {
    this.targets.push(target);
  }

  unobserve() {}
  disconnect() {}

  trigger() {
    this.callback([], this as unknown as ResizeObserver);
  }
}

describe("BrowserTabView", () => {
  const originalResizeObserver = globalThis.ResizeObserver;

  beforeEach(() => {
    FakeResizeObserver.instances = [];
    globalThis.ResizeObserver =
      FakeResizeObserver as unknown as typeof ResizeObserver;
  });

  afterEach(() => {
    cleanup();
    globalThis.ResizeObserver = originalResizeObserver;
    document.body.innerHTML = "";
  });

  it("handles toolbar navigation, URL editing, loading Stop/Reload, external open, and failed-load Retry + Details", async () => {
    const { client, emit } = createMockBrowserClient();
    const onTabChange = vi.fn();

    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-1"
          owner={OWNER}
          initialUrl="http://localhost:5174/tickets"
          active
          browserSupported
          client={client}
          onTabChange={onTabChange}
        />
      </TooltipProvider>,
    );

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });

    // Initially loading: Reload swaps to Stop (Design v4 draws no progress line).
    expect(
      screen.queryByRole("progressbar", { name: "Loading page" }),
    ).toBeNull();
    const stopButton = screen.getByRole("button", { name: "Stop" });
    fireEvent.click(stopButton);
    expect(client.stop).toHaveBeenCalledWith("browser-1");

    // Backend reports navigation finished with Back/Forward enabled.
    emit({
      kind: "navigation-state",
      tabId: "browser-1",
      owner: OWNER,
      url: "http://localhost:5174/tickets/T-1",
      loading: false,
      canGoBack: true,
      canGoForward: true,
    });
    emit({
      kind: "title-changed",
      tabId: "browser-1",
      owner: OWNER,
      title: "T-1 · ticketd web",
    });

    expect(onTabChange).toHaveBeenCalledWith({ title: "T-1 · ticketd web" });

    // Back, Forward, Reload, and Open in your browser buttons.
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    expect(client.goBack).toHaveBeenCalledWith("browser-1");

    fireEvent.click(screen.getByRole("button", { name: "Forward" }));
    expect(client.goForward).toHaveBeenCalledWith("browser-1");

    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(client.reload).toHaveBeenCalledWith("browser-1");

    emit({
      kind: "navigation-state",
      tabId: "browser-1",
      owner: OWNER,
      url: "http://localhost:5174/tickets/T-1",
      loading: false,
      canGoBack: true,
      canGoForward: false,
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Open in your browser" }),
    );
    expect(client.openExternalUrl).toHaveBeenCalledWith(
      "http://localhost:5174/tickets/T-1",
    );

    // Address bar: blurred shows bold host + muted path; Escape restores; Enter navigates.
    const addressDisplay = screen.getByRole("button", { name: "Address" });
    expect(addressDisplay.querySelector("b")?.textContent).toBe(
      "localhost:5174",
    );
    expect(addressDisplay.textContent).toBe("localhost:5174/tickets/T-1");

    fireEvent.click(addressDisplay);
    const input = screen.getByRole("textbox", { name: "Address" });
    fireEvent.change(input, { target: { value: "example.com/discard" } });
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.getByRole("button", { name: "Address" }).textContent).toBe(
      "localhost:5174/tickets/T-1",
    );

    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Address" }),
    );
    expect(client.navigate).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Address" }));
    const editInput = screen.getByRole("textbox", { name: "Address" });
    fireEvent.change(editInput, { target: { value: "vite.dev/guide" } });
    fireEvent.submit(editInput.closest("form")!);
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Address" }),
    );

    await waitFor(() => {
      expect(client.navigate).toHaveBeenCalledWith(
        "browser-1",
        "vite.dev/guide",
      );
    });

    // Failed load renders .es state with host, Try again, and collapsible Details.
    emit({
      kind: "load-failed",
      tabId: "browser-1",
      owner: OWNER,
      url: "http://localhost:5174/settings",
      message: "ERR_CONNECTION_REFUSED on 127.0.0.1:5174",
    });

    expect(screen.getByText("Couldn’t open localhost:5174")).toBeTruthy();
    expect(
      screen.getByText(
        "Nothing is running on port 5174. Start the dev server, then try again.",
      ),
    ).toBeTruthy();
    // Native webview is hidden so the React failed-load card is visible.
    expect(client.setVisible).toHaveBeenCalledWith("browser-1", false);

    // Raw error is hidden behind Details until clicked; Details is a plain ghost button (no chevron)
    // and reveals details in the footnote slot below the actions row.
    expect(
      screen.queryByText("ERR_CONNECTION_REFUSED on 127.0.0.1:5174"),
    ).toBeNull();
    const detailsButton = screen.getByRole("button", { name: "Details" });
    expect(detailsButton.getAttribute("aria-expanded")).toBe("false");
    expect(detailsButton.querySelector("svg")).toBeNull();
    fireEvent.click(detailsButton);
    expect(detailsButton.getAttribute("aria-expanded")).toBe("true");
    const detailsText = screen.getByText(
      "ERR_CONNECTION_REFUSED on 127.0.0.1:5174",
    );
    expect(detailsText.closest(".ui-empty-footnote")).not.toBeNull();
    expect(detailsText.closest(".ui-empty-actions")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => {
      expect(client.navigate).toHaveBeenCalledWith(
        "browser-1",
        "http://localhost:5174/settings",
      );
    });
  });

  it("syncs viewport bounds on ResizeObserver and visibility on active prop changes", async () => {
    const { client } = createMockBrowserClient();
    let currentRect = mockRect(520, 88, 480, 620);

    const { rerender, container } = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-bounds"
          owner={OWNER}
          initialUrl="https://example.com/"
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );

    const viewport = container.querySelector<HTMLElement>(
      '[data-slot="browser-viewport"]',
    )!;
    viewport.getBoundingClientRect = () => currentRect;

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
      expect(FakeResizeObserver.instances.length).toBeGreaterThan(0);
    });

    // Resize updates native webview bounds.
    currentRect = mockRect(460, 88, 540, 680);
    act(() => {
      for (const observer of FakeResizeObserver.instances) {
        observer.trigger();
      }
    });

    await waitFor(() => {
      expect(client.setBounds).toHaveBeenCalledWith("browser-bounds", {
        x: 460,
        y: 88,
        width: 540,
        height: 680,
      });
    });

    // Switching away hides the native webview; switching back restores it.
    rerender(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-bounds"
          owner={OWNER}
          initialUrl="https://example.com/"
          active={false}
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );
    await waitFor(() => {
      expect(client.setVisible).toHaveBeenCalledWith("browser-bounds", false);
    });

    rerender(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-bounds"
          owner={OWNER}
          initialUrl="https://example.com/"
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );
    await waitFor(() => {
      expect(client.setVisible).toHaveBeenLastCalledWith(
        "browser-bounds",
        true,
      );
    });
  });

  it("hides the native page behind the waiting line and counts each load from zero", async () => {
    vi.useFakeTimers();
    const { client, emit } = createMockBrowserClient();
    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-1"
          owner={OWNER}
          initialUrl="https://slow.example.com"
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(document.querySelector(".browser-wait")?.textContent).toBe(
      "Waiting for slow.example.com · 10s",
    );
    expect(client.setVisible).toHaveBeenLastCalledWith("browser-1", false);

    fireEvent.click(screen.getByRole("button", { name: "Address" }));
    const address = screen.getByRole("textbox", { name: "Address" });
    fireEvent.change(address, { target: { value: "other.example.com" } });
    await act(async () => {
      fireEvent.submit(address.closest("form")!);
    });
    expect(document.querySelector(".browser-wait")).toBeNull();
    expect(client.setVisible).toHaveBeenLastCalledWith("browser-1", true);

    // The site answers and goes on fetching its pictures: the page stays in view.
    act(() =>
      emit({
        kind: "navigation-state",
        tabId: "browser-1",
        owner: OWNER,
        url: "https://other.example.com/",
        loading: true,
        canGoBack: true,
        canGoForward: false,
      }),
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_000);
    });
    expect(document.querySelector(".browser-wait")).toBeNull();
    expect(client.setVisible).toHaveBeenLastCalledWith("browser-1", true);
    vi.useRealTimers();
  });

  it("integrates overlay screenshot-swap coordinator when ticketd dialogs and nested menus overlap", async () => {
    const { client } = createMockBrowserClient();
    const frames = createManualFrames();

    const { container } = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-overlay"
          owner={OWNER}
          initialUrl="https://example.com/"
          active
          browserSupported
          client={client}
          scheduleFrame={frames.scheduleFrame}
          cancelFrame={frames.cancelFrame}
        />
      </TooltipProvider>,
    );

    const viewport = container.querySelector<HTMLElement>(
      '[data-slot="browser-viewport"]',
    )!;
    viewport.getBoundingClientRect = () => mockRect(600, 88, 500, 600);

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });

    // Mount overlapping dialog -> screenshot captured + placeholder image rendered.
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.getBoundingClientRect = () => mockRect(650, 120, 320, 300);
    document.body.appendChild(dialog);

    await waitFor(() => {
      expect(client.captureScreenshot).toHaveBeenCalledWith("browser-overlay");
      const img = container.querySelector<HTMLImageElement>(
        ".browser-placeholder-img",
      );
      expect(img?.getAttribute("src")).toBe("data:image/png;base64,SHOT");
    });

    frames.flushAll();
    expect(client.setVisible).toHaveBeenCalledWith("browser-overlay", false);

    // Mount nested menu -> live view stays hidden without re-capturing.
    const menu = document.createElement("div");
    menu.setAttribute("role", "menu");
    menu.getBoundingClientRect = () => mockRect(700, 180, 200, 140);
    document.body.appendChild(menu);

    menu.remove();
    await act(async () => {
      await new Promise<void>((resolve) => setTimeout(resolve, 0));
    });
    expect(
      container.querySelector('[data-slot="browser-placeholder"]'),
    ).not.toBeNull();

    // Closing final dialog restores live view and clears placeholder.
    dialog.remove();
    await waitFor(() => {
      expect(client.setVisible).toHaveBeenLastCalledWith(
        "browser-overlay",
        true,
      );
      expect(
        container.querySelector('[data-slot="browser-placeholder"]'),
      ).toBeNull();
    });
  });

  it("opens clicked pop-ups in a new tab and handles one-time unsolicited pop-ups without duplicates", async () => {
    const { client, emit } = createMockBrowserClient();
    const onOpenNewTab = vi.fn();
    const onSignInWindowChange = vi.fn();

    // Simulate real Rust backend: openUnsolicitedPopup emits popup-tab-requested AND returns the URL.
    vi.mocked(client.openUnsolicitedPopup).mockImplementation(async (id) => {
      emit({
        kind: "notices-cleared",
        tabId: id,
        owner: OWNER,
      });
      emit({
        kind: "popup-tab-requested",
        sourceTabId: id,
        owner: OWNER,
        url: "https://pay.example.com/checkout",
      });
      return "https://pay.example.com/checkout";
    });

    const { container } = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-pop"
          owner={OWNER}
          initialUrl="https://shop.example.com/"
          active
          browserSupported
          client={client}
          onOpenNewTab={onOpenNewTab}
          onSignInWindowChange={onSignInWindowChange}
        />
      </TooltipProvider>,
    );

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });

    // User-initiated popup opens new tab; events from other tabs are ignored.
    emit({
      kind: "popup-tab-requested",
      sourceTabId: "other-tab",
      owner: OWNER,
      url: "https://ignored.example.com/",
    });
    emit({
      kind: "popup-tab-requested",
      sourceTabId: "browser-pop",
      owner: OWNER,
      url: "https://docs.example.com/guide",
    });
    expect(onOpenNewTab).toHaveBeenCalledTimes(1);
    expect(onOpenNewTab).toHaveBeenCalledWith("https://docs.example.com/guide");

    // Unsolicited popup shows docked notice below .page and opens once on click.
    emit({
      kind: "popup-blocked",
      tabId: "browser-pop",
      owner: OWNER,
      url: "https://pay.example.com/checkout",
    });
    expect(screen.getByText(/Pop-up blocked/)).toBeTruthy();
    expect(screen.getByText(/pay\.example\.com/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Open in a tab" }));
    await waitFor(() => {
      expect(client.openUnsolicitedPopup).toHaveBeenCalledWith("browser-pop");
    });
    expect(onOpenNewTab).toHaveBeenCalledTimes(2);
    expect(onOpenNewTab).toHaveBeenLastCalledWith(
      "https://pay.example.com/checkout",
    );
    expect(screen.queryByText(/Pop-up blocked/)).toBeNull();

    // Sign-in window lifecycle updates attribute & callback.
    emit({
      kind: "sign-in-window-opened",
      windowLabel: "browser-signin-1",
      sourceTabId: "browser-pop",
      owner: OWNER,
      url: "https://accounts.example.com/oauth",
    });
    expect(onSignInWindowChange).toHaveBeenCalledWith(true);
    expect(
      container
        .querySelector('[data-slot="browser-tab"]')
        ?.hasAttribute("data-signin-open"),
    ).toBe(true);

    emit({
      kind: "sign-in-window-closed",
      windowLabel: "browser-signin-1",
      sourceTabId: "browser-pop",
      owner: OWNER,
    });
    expect(onSignInWindowChange).toHaveBeenLastCalledWith(false);
    expect(
      container
        .querySelector('[data-slot="browser-tab"]')
        ?.hasAttribute("data-signin-open"),
    ).toBe(false);
  });

  it("handles one-row download replacement, Show in Finder, clear on navigation, device permissions, and silent notifications", async () => {
    const { client, emit } = createMockBrowserClient();
    const revealDownload = vi.fn();

    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-notices"
          owner={OWNER}
          initialUrl="https://app.example.com/"
          active
          browserSupported
          client={client}
          revealDownload={revealDownload}
          isWindows={false}
        />
      </TooltipProvider>,
    );

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });

    // First download completed.
    emit({
      kind: "download-notice",
      tabId: "browser-notices",
      owner: OWNER,
      filename: "first.csv",
      path: "/Users/tester/Downloads/first.csv",
      status: "completed",
    });
    expect(screen.getByText("Downloaded first.csv")).toBeTruthy();

    // Second download replaces the single notice row (never stacks two rows).
    emit({
      kind: "download-notice",
      tabId: "browser-notices",
      owner: OWNER,
      filename: "second.csv",
      path: "/Users/tester/Downloads/second.csv",
      status: "completed",
    });
    expect(screen.queryByText("Downloaded first.csv")).toBeNull();
    expect(screen.getByText("Downloaded second.csv")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Show in Finder" }));
    expect(revealDownload).toHaveBeenCalledWith(
      "/Users/tester/Downloads/second.csv",
    );

    // Silent notification denial does NOT show a notice or replace the current notice.
    emit({
      kind: "permission-denied",
      tabId: "browser-notices",
      owner: OWNER,
      permission: "notifications",
      offerExternal: false,
      url: "https://app.example.com/",
    });
    expect(screen.getByText("Downloaded second.csv")).toBeTruthy();
    expect(screen.queryByText(/blocked in ticketd/)).toBeNull();

    // Navigating away clears the notice.
    emit({
      kind: "notices-cleared",
      tabId: "browser-notices",
      owner: OWNER,
    });
    expect(screen.queryByText("Downloaded second.csv")).toBeNull();

    // Camera denial shows external offer and invokes browser_open_external_url.
    emit({
      kind: "permission-denied",
      tabId: "browser-notices",
      owner: OWNER,
      permission: "camera",
      offerExternal: true,
      url: "https://huddle.example.com/standup",
    });
    const noticeRow = screen.getByRole("status");
    expect(
      within(noticeRow).getByText("Camera blocked in ticketd"),
    ).toBeTruthy();
    fireEvent.click(
      within(noticeRow).getByRole("button", { name: "Open in your browser" }),
    );
    expect(client.openExternalUrl).toHaveBeenCalledWith(
      "https://huddle.example.com/standup",
    );
  });

  it("renders external-open fallback card on Linux without invoking embedded commands", () => {
    const { client } = createMockBrowserClient();

    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-linux"
          owner={OWNER}
          initialUrl="https://docs.example.com/linux"
          active
          browserSupported={false}
          client={client}
        />
      </TooltipProvider>,
    );

    expect(
      screen.getByText("Browser tabs aren’t available on Linux yet"),
    ).toBeTruthy();
    expect(screen.getByText("https://docs.example.com/linux")).toBeTruthy();

    expect(client.openTab).not.toHaveBeenCalled();
    expect(client.setBounds).not.toHaveBeenCalled();
    expect(client.setVisible).not.toHaveBeenCalled();
    expect(client.captureScreenshot).not.toHaveBeenCalled();
    expect(client.listenEvents).not.toHaveBeenCalled();

    fireEvent.click(
      screen.getByRole("button", { name: "Open in your browser" }),
    );
    expect(client.openExternalUrl).toHaveBeenCalledWith(
      "https://docs.example.com/linux",
    );
  });

  it("does not re-open or hide the native webview when initialUrl prop updates after navigation", async () => {
    const { client } = createMockBrowserClient();
    const onKeepPreview = vi.fn();

    const { rerender } = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-stable"
          owner={OWNER}
          initialUrl="https://example.com/page-1"
          active
          browserSupported
          onKeepPreview={onKeepPreview}
          client={client}
        />
      </TooltipProvider>,
    );

    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });
    vi.mocked(client.setVisible).mockClear();

    // Parent updates tab.url -> initialUrl prop changes while tabId stays the same.
    rerender(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-stable"
          owner={OWNER}
          initialUrl="https://example.com/page-2"
          active
          browserSupported
          onKeepPreview={onKeepPreview}
          client={client}
        />
      </TooltipProvider>,
    );

    await Promise.resolve();
    expect(client.openTab).toHaveBeenCalledTimes(1);
    expect(client.setVisible).not.toHaveBeenCalledWith("browser-stable", false);

    // Submitting a URL in the address bar calls onKeepPreview to keep a preview Browser tab.
    fireEvent.click(screen.getByRole("button", { name: "Address" }));
    const input = screen.getByRole("textbox", { name: "Address" });
    fireEvent.change(input, {
      target: { value: "https://example.com/page-3" },
    });
    fireEvent.submit(input.closest("form")!);

    expect(onKeepPreview).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(client.navigate).toHaveBeenCalledWith(
        "browser-stable",
        "https://example.com/page-3",
      );
    });
  });

  it("formats bridge failures through describeFailure and exposes raw error text under Details", async () => {
    const { client } = createMockBrowserClient();
    vi.mocked(client.openTab).mockRejectedValueOnce({
      code: "rejected",
      message: "Internal ticketd preview addresses cannot open in the Browser.",
    });

    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-err"
          owner={OWNER}
          initialUrl="http://127.0.0.1:41234/"
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );

    expect(
      await screen.findByText("Couldn’t open 127.0.0.1:41234"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(
      screen.getByText(
        "Internal ticketd preview addresses cannot open in the Browser.",
      ),
    ).toBeTruthy();
  });

  it("disables Reload on blank tabs, guards empty Linux fallback, and clears notices on Back/Forward/Reload", async () => {
    const { client, emit } = createMockBrowserClient();

    // Blank tab disables Reload and Open in your browser.
    const blank = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-blank"
          owner={OWNER}
          initialUrl=""
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );
    expect(
      (screen.getByRole("button", { name: "Reload" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    blank.unmount();

    // Linux fallback with empty URL omits the Open in your browser action and URL footnote.
    const linuxBlank = render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-linux-blank"
          owner={OWNER}
          initialUrl=""
          active
          browserSupported={false}
          client={client}
        />
      </TooltipProvider>,
    );
    expect(
      screen.getByText("Browser tabs aren’t available on Linux yet"),
    ).toBeTruthy();
    expect(
      screen.queryByRole("button", { name: "Open in your browser" }),
    ).toBeNull();
    expect(
      linuxBlank.container.querySelector(".browser-fallback-url"),
    ).toBeNull();
    linuxBlank.unmount();

    // Clicking Back, Forward, or Reload clears an active notice.
    render(
      <TooltipProvider>
        <BrowserTabView
          tabId="browser-clear-notice"
          owner={OWNER}
          initialUrl="https://example.com/"
          active
          browserSupported
          client={client}
        />
      </TooltipProvider>,
    );
    await waitFor(() => {
      expect(client.openTab).toHaveBeenCalledTimes(1);
    });
    emit({
      kind: "navigation-state",
      tabId: "browser-clear-notice",
      owner: OWNER,
      url: "https://example.com/page",
      loading: false,
      canGoBack: true,
      canGoForward: true,
    });

    for (const label of ["Back", "Forward", "Reload"] as const) {
      emit({
        kind: "popup-blocked",
        tabId: "browser-clear-notice",
        owner: OWNER,
        url: "https://ads.example.com/promo",
      });
      expect(screen.getByText(/Pop-up blocked/)).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: label }));
      expect(screen.queryByText(/Pop-up blocked/)).toBeNull();
      if (label === "Reload") {
        emit({
          kind: "navigation-state",
          tabId: "browser-clear-notice",
          owner: OWNER,
          url: "https://example.com/page",
          loading: false,
          canGoBack: true,
          canGoForward: true,
        });
      }
    }
  });

  describe("site requests", () => {
    async function setup(tabId = "browser-req") {
      const { client, emit } = createMockBrowserClient();
      render(
        <TooltipProvider>
          <BrowserTabView
            tabId={tabId}
            owner={OWNER}
            initialUrl="https://meet.google.com/"
            active
            browserSupported
            client={client}
          />
        </TooltipProvider>,
      );
      await waitFor(() => expect(client.openTab).toHaveBeenCalledTimes(1));
      return { client, emit, tabId };
    }

    it.each([
      [["camera"], "use your camera"],
      [["microphone"], "use your microphone"],
      [["camera", "microphone"], "use your camera and microphone"],
      [["location"], "use your location"],
      [["clipboard-read"], "read your clipboard"],
    ] as const)("words %j as %s", async (permissions, words) => {
      const { emit, tabId } = await setup();
      emit({
        kind: "permission-requested",
        tabId,
        owner: OWNER,
        requestId: "r1",
        origin: "https://meet.google.com",
        permissions: [...permissions],
      });
      const bar = screen.getByRole("group", {
        name: "Site permission request",
      });
      expect(bar.textContent).toContain(`meet.google.com wants to ${words}`);
      expect(bar.textContent).not.toContain("https://");
    });

    it("answers a permission and removes the bar", async () => {
      const { client, emit, tabId } = await setup();
      const request = {
        kind: "permission-requested" as const,
        tabId,
        owner: OWNER,
        requestId: "r1",
        origin: "https://meet.google.com",
        permissions: ["camera" as const],
      };
      emit(request);
      fireEvent.click(screen.getByRole("button", { name: "Don’t allow" }));
      expect(client.answerPermission).toHaveBeenCalledWith("r1", false);
      expect(screen.queryByRole("group")).toBeNull();

      emit({ ...request, requestId: "r2" });
      fireEvent.click(screen.getByRole("button", { name: "Allow" }));
      expect(client.answerPermission).toHaveBeenLastCalledWith("r2", true);
      expect(screen.queryByRole("group")).toBeNull();
    });

    it("removes a permission bar on request-ended, ignoring other requests and tabs", async () => {
      const { emit, tabId } = await setup();
      emit({
        kind: "permission-requested",
        tabId,
        owner: OWNER,
        requestId: "r1",
        origin: "https://meet.google.com",
        permissions: ["camera"],
      });
      emit({
        kind: "permission-request-ended",
        tabId,
        owner: OWNER,
        requestId: "other",
      });
      expect(screen.getByRole("group")).toBeTruthy();
      emit({
        kind: "permission-request-ended",
        tabId: "elsewhere",
        owner: OWNER,
        requestId: "r1",
      });
      expect(screen.getByRole("group")).toBeTruthy();
      emit({
        kind: "permission-request-ended",
        tabId,
        owner: OWNER,
        requestId: "r1",
      });
      expect(screen.queryByRole("group")).toBeNull();
    });

    it("ignores requests for another tab", async () => {
      const { emit } = await setup();
      emit({
        kind: "permission-requested",
        tabId: "elsewhere",
        owner: OWNER,
        requestId: "r1",
        origin: "https://meet.google.com",
        permissions: ["camera"],
      });
      expect(screen.queryByRole("group")).toBeNull();
    });

    it("asks to open another app, one bar per tab, and answers each action", async () => {
      const { client, emit, tabId } = await setup();
      const event = {
        kind: "external-app-requested" as const,
        tabId,
        owner: OWNER,
        origin: "https://meet.google.com",
        scheme: "zoommtg",
        url: "zoommtg://zoom.us/join?confno=1",
      };
      emit({ ...event, requestId: "e1" });
      emit({ ...event, requestId: "e2" });
      expect(screen.getAllByRole("group")).toHaveLength(1);
      const bar = screen.getByRole("group");
      expect(bar.textContent).toContain(
        "meet.google.com wants to open a zoommtg: link in another app",
      );

      fireEvent.click(screen.getByRole("button", { name: "Open" }));
      expect(client.answerExternalApp).toHaveBeenLastCalledWith("e2", "open");
      expect(screen.queryByRole("group")).toBeNull();

      emit({ ...event, requestId: "e3" });
      fireEvent.click(
        screen.getByRole("button", { name: "Always for this site" }),
      );
      expect(client.answerExternalApp).toHaveBeenLastCalledWith("e3", "always");

      emit({ ...event, requestId: "e4" });
      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      expect(client.answerExternalApp).toHaveBeenLastCalledWith("e4", "cancel");

      emit({ ...event, requestId: "e5" });
      emit({
        kind: "external-app-request-ended",
        tabId,
        owner: OWNER,
        requestId: "e5",
      });
      expect(screen.queryByRole("group")).toBeNull();
    });

    const permissionRequest = (
      tabId: string,
      requestId: string,
    ): BrowserEvent =>
      ({
        kind: "permission-requested",
        tabId,
        owner: OWNER,
        requestId,
        origin: "https://meet.google.com",
        permissions: ["camera"],
      }) as BrowserEvent;
    const externalRequest = (tabId: string, requestId: string): BrowserEvent =>
      ({
        kind: "external-app-requested",
        tabId,
        owner: OWNER,
        requestId,
        origin: "https://meet.google.com",
        scheme: "zoommtg",
        url: "zoommtg://zoom.us/join",
      }) as BrowserEvent;

    it("shows two permission requests one after the other", async () => {
      const { client, emit, tabId } = await setup();
      emit(permissionRequest(tabId, "p1"));
      emit({
        ...permissionRequest(tabId, "p2"),
        permissions: ["microphone"],
      } as BrowserEvent);
      expect(screen.getByRole("group").textContent).toContain("your camera");
      fireEvent.click(screen.getByRole("button", { name: "Allow" }));
      expect(client.answerPermission).toHaveBeenLastCalledWith("p1", true);
      expect(screen.getByRole("group").textContent).toContain(
        "your microphone",
      );
      fireEvent.click(screen.getByRole("button", { name: "Don’t allow" }));
      expect(client.answerPermission).toHaveBeenLastCalledWith("p2", false);
      expect(screen.queryByRole("group")).toBeNull();
    });

    it("answers a permission and an external-app request in order", async () => {
      const { client, emit, tabId } = await setup();
      emit(externalRequest(tabId, "e1"));
      emit(permissionRequest(tabId, "p1"));
      expect(screen.getByRole("group").textContent).toContain("zoommtg:");
      fireEvent.click(screen.getByRole("button", { name: "Open" }));
      expect(client.answerExternalApp).toHaveBeenCalledWith("e1", "open");
      expect(screen.getByRole("group").textContent).toContain("your camera");
      fireEvent.click(screen.getByRole("button", { name: "Allow" }));
      expect(client.answerPermission).toHaveBeenCalledWith("p1", true);
      expect(screen.queryByRole("group")).toBeNull();
    });

    it("drops a replaced external-app request on its ended event", async () => {
      const { client, emit, tabId } = await setup();
      emit(externalRequest(tabId, "e1"));
      emit(permissionRequest(tabId, "p1"));
      emit(externalRequest(tabId, "e2"));
      emit({
        kind: "external-app-request-ended",
        tabId,
        owner: OWNER,
        requestId: "e1",
      });
      // The permission request is still first; e2 waits behind it.
      expect(screen.getByRole("group").textContent).toContain("your camera");
      fireEvent.click(screen.getByRole("button", { name: "Allow" }));
      expect(screen.getByRole("group").textContent).toContain("zoommtg:");
      fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
      expect(client.answerExternalApp).toHaveBeenCalledTimes(1);
      expect(client.answerExternalApp).toHaveBeenCalledWith("e2", "cancel");
    });

    it("denies and cancels every queued request on unmount, and nothing else", async () => {
      const { client, emit, tabId } = await setup();
      emit(permissionRequest(tabId, "p1"));
      emit(permissionRequest(tabId, "p2"));
      emit(externalRequest(tabId, "e1"));
      fireEvent.click(screen.getByRole("button", { name: "Allow" }));
      expect(client.answerPermission).toHaveBeenCalledTimes(1);
      cleanup();
      expect(client.answerPermission).toHaveBeenCalledTimes(2);
      expect(client.answerPermission).toHaveBeenLastCalledWith("p2", false);
      expect(client.answerExternalApp).toHaveBeenCalledTimes(1);
      expect(client.answerExternalApp).toHaveBeenCalledWith("e1", "cancel");
    });

    it("does not answer anything when unmounting with no requests", async () => {
      const { client } = await setup();
      cleanup();
      expect(client.answerPermission).not.toHaveBeenCalled();
      expect(client.answerExternalApp).not.toHaveBeenCalled();
    });

    it("says screen sharing is not available and offers the browser", async () => {
      const { client, emit, tabId } = await setup();
      emit({
        kind: "permission-denied",
        tabId,
        owner: OWNER,
        permission: "display-capture",
        offerExternal: true,
        url: "https://meet.google.com/abc",
      });
      expect(
        screen.getByText("Screen sharing isn’t available in ticketd"),
      ).toBeTruthy();
      fireEvent.click(
        within(screen.getByRole("status")).getByRole("button", {
          name: "Open in your browser",
        }),
      );
      expect(client.openExternalUrl).toHaveBeenCalledWith(
        "https://meet.google.com/abc",
      );
    });
  });
});
