import { beforeEach, describe, expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@/lib/api/bridge-failure";
import {
  BROWSER_EVENT,
  browserClient,
  type BrowserEvent,
} from "@/lib/api/browser";

vi.mock("@/lib/api/bridge-failure", () => ({
  invoke: vi.fn(),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(),
}));

describe("browserClient", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("wraps all 15 native browser_* Tauri commands with expected payloads", async () => {
    const owner = { kind: "chat" as const, id: "chat-1" };
    const bounds = { x: 100, y: 80, width: 520, height: 640 };

    vi.mocked(invoke).mockResolvedValueOnce(true);
    await expect(browserClient.isSupported()).resolves.toBe(true);
    expect(invoke).toHaveBeenLastCalledWith("browser_is_supported");

    vi.mocked(invoke).mockResolvedValueOnce({
      tabId: "tab-1",
      webviewLabel: "browser-tab-tab-1",
      owner,
      url: "https://example.com/",
      title: "",
      loading: true,
      visible: true,
      canGoBack: false,
      canGoForward: false,
    });
    await browserClient.openTab({
      owner,
      tabId: "tab-1",
      url: "https://example.com/",
      bounds,
      visible: true,
    });
    expect(invoke).toHaveBeenLastCalledWith("browser_open_tab", {
      owner,
      tabId: "tab-1",
      url: "https://example.com/",
      bounds,
      visible: true,
    });

    vi.mocked(invoke).mockResolvedValueOnce({
      tabId: "tab-1",
      webviewLabel: "browser-tab-tab-1",
      owner,
      url: "http://localhost:5174/",
      title: "",
      loading: true,
      visible: true,
      canGoBack: true,
      canGoForward: false,
    });
    await browserClient.navigate("tab-1", "localhost:5174");
    expect(invoke).toHaveBeenLastCalledWith("browser_navigate", {
      tabId: "tab-1",
      url: "localhost:5174",
    });

    await browserClient.goBack("tab-1");
    expect(invoke).toHaveBeenLastCalledWith("browser_go_back", {
      tabId: "tab-1",
    });

    await browserClient.goForward("tab-1");
    expect(invoke).toHaveBeenLastCalledWith("browser_go_forward", {
      tabId: "tab-1",
    });

    await browserClient.reload("tab-1");
    expect(invoke).toHaveBeenLastCalledWith("browser_reload", {
      tabId: "tab-1",
    });

    await browserClient.stop("tab-1");
    expect(invoke).toHaveBeenLastCalledWith("browser_stop", {
      tabId: "tab-1",
    });

    await browserClient.setBounds("tab-1", bounds);
    expect(invoke).toHaveBeenLastCalledWith("browser_set_bounds", {
      tabId: "tab-1",
      bounds,
    });

    await browserClient.setVisible("tab-1", false);
    expect(invoke).toHaveBeenLastCalledWith("browser_set_visible", {
      tabId: "tab-1",
      visible: false,
    });

    vi.mocked(invoke).mockResolvedValueOnce({
      status: "captured",
      dataUrl: "data:image/png;base64,ABC",
      width: 520,
      height: 640,
    });
    await expect(browserClient.captureScreenshot("tab-1")).resolves.toEqual({
      status: "captured",
      dataUrl: "data:image/png;base64,ABC",
      width: 520,
      height: 640,
    });
    expect(invoke).toHaveBeenLastCalledWith("browser_capture_screenshot", {
      tabId: "tab-1",
    });

    await browserClient.closeTab("tab-1");
    expect(invoke).toHaveBeenLastCalledWith("browser_close_tab", {
      tabId: "tab-1",
    });

    vi.mocked(invoke).mockResolvedValueOnce(2);
    await expect(browserClient.closeOwnerTabs(owner)).resolves.toBe(2);
    expect(invoke).toHaveBeenLastCalledWith("browser_close_owner_tabs", {
      owner,
    });

    vi.mocked(invoke).mockResolvedValueOnce("https://pay.example.com/");
    await expect(browserClient.openUnsolicitedPopup("tab-1")).resolves.toBe(
      "https://pay.example.com/",
    );
    expect(invoke).toHaveBeenLastCalledWith("browser_open_unsolicited_popup", {
      tabId: "tab-1",
    });

    await browserClient.clearBrowsingData();
    expect(invoke).toHaveBeenLastCalledWith("browser_clear_browsing_data");

    await browserClient.openExternalUrl("https://example.com/");
    expect(invoke).toHaveBeenLastCalledWith("browser_open_external_url", {
      url: "https://example.com/",
    });
  });

  it("answers site questions and lists or removes remembered answers", async () => {
    await browserClient.answerPermission("req-1", true);
    expect(invoke).toHaveBeenLastCalledWith("browser_answer_permission", {
      requestId: "req-1",
      allow: true,
    });

    await browserClient.answerExternalApp("req-2", "always");
    expect(invoke).toHaveBeenLastCalledWith("browser_answer_external_app", {
      requestId: "req-2",
      action: "always",
    });

    const decisions = [
      {
        origin: "https://meet.example.com",
        kind: "camera",
        scheme: null,
        allowed: true,
      },
      {
        origin: "https://example.com",
        kind: "external-app",
        scheme: "zoommtg",
        allowed: true,
      },
    ];
    vi.mocked(invoke).mockResolvedValueOnce(decisions);
    await expect(browserClient.listSiteDecisions()).resolves.toEqual(decisions);
    expect(invoke).toHaveBeenLastCalledWith("browser_site_decisions_list");

    vi.mocked(invoke).mockResolvedValueOnce([{ origin: "https://x.test" }]);
    await expect(browserClient.listSiteDecisions()).rejects.toThrow();

    await browserClient.removeSiteDecision(
      "https://example.com",
      "external-app",
      "zoommtg",
    );
    expect(invoke).toHaveBeenLastCalledWith("browser_site_decision_remove", {
      origin: "https://example.com",
      kind: "external-app",
      scheme: "zoommtg",
    });
  });

  it("parses the question events", async () => {
    const owner = { kind: "chat" as const, id: "chat-1" };
    const callbacks: Array<(ev: { payload: unknown }) => void> = [];
    vi.mocked(listen).mockImplementationOnce(async (_event, cb) => {
      callbacks.push(cb as (ev: { payload: unknown }) => void);
      return () => {};
    });
    const received: BrowserEvent[] = [];
    await browserClient.listenEvents((ev) => received.push(ev));
    const events = [
      {
        kind: "permission-requested",
        tabId: "tab-1",
        owner,
        requestId: "req-1",
        origin: "https://meet.example.com",
        permissions: ["camera", "microphone"],
      },
      {
        kind: "permission-request-ended",
        tabId: "tab-1",
        owner,
        requestId: "req-1",
      },
      {
        kind: "external-app-requested",
        tabId: "tab-1",
        owner,
        requestId: "req-2",
        origin: "https://example.com",
        scheme: "zoommtg",
        url: "zoommtg://zoom.us/join",
      },
      {
        kind: "external-app-request-ended",
        tabId: "tab-1",
        owner,
        requestId: "req-2",
      },
    ];
    for (const payload of events) callbacks[0]?.({ payload });
    callbacks[0]?.({
      payload: { ...events[0], permissions: ["notifications"] },
    });
    expect(received).toEqual(events);
  });

  it("subscribes to ticketd://browser-event and unwraps payloads", async () => {
    const unlisten = vi.fn();
    const capturedCallbacks: Array<(ev: { payload: BrowserEvent }) => void> =
      [];

    vi.mocked(listen).mockImplementationOnce(async (_event, cb) => {
      capturedCallbacks.push(cb as (ev: { payload: BrowserEvent }) => void);
      return unlisten;
    });

    const received: BrowserEvent[] = [];
    const dispose = await browserClient.listenEvents((ev) => received.push(ev));

    expect(listen).toHaveBeenCalledWith(BROWSER_EVENT, expect.any(Function));

    const sample: BrowserEvent = { kind: "browsing-data-cleared" };
    capturedCallbacks[0]?.({ payload: sample });
    expect(received).toEqual([sample]);

    dispose();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("validates invoke responses and event payloads at runtime with Zod", async () => {
    vi.mocked(invoke).mockResolvedValueOnce({ invalid: true });
    await expect(
      browserClient.openTab({
        owner: { kind: "chat", id: "chat-1" },
        tabId: "tab-bad",
        url: "https://example.com/",
        bounds: { x: 0, y: 0, width: 400, height: 300 },
        visible: true,
      }),
    ).rejects.toThrow();

    vi.mocked(invoke).mockResolvedValueOnce({ status: "bogus" });
    await expect(browserClient.captureScreenshot("tab-1")).rejects.toThrow();

    const capturedCallbacks: Array<(ev: { payload: unknown }) => void> = [];
    vi.mocked(listen).mockImplementationOnce(async (_event, cb) => {
      capturedCallbacks.push(cb as (ev: { payload: unknown }) => void);
      return () => {};
    });

    const received: BrowserEvent[] = [];
    await browserClient.listenEvents((ev) => received.push(ev));

    capturedCallbacks[0]?.({ payload: { kind: "not-a-real-event" } });
    capturedCallbacks[0]?.({ payload: { kind: "title-changed", tabId: 42 } });
    expect(received).toEqual([]);

    const valid: BrowserEvent = { kind: "browsing-data-cleared" };
    capturedCallbacks[0]?.({ payload: valid });
    expect(received).toEqual([valid]);
  });
});
