// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import type { BrowserScreenshotResult } from "@/lib/api/browser";
import {
  createBrowserOverlayCoordinator,
  rectsOverlap,
  type BrowserOverlayPlaceholder,
  type OverlapRect,
} from "./overlay-coordinator";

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

function createOverlayElement(
  attrs: Record<string, string>,
  rect: DOMRect,
): HTMLDivElement {
  const el = document.createElement("div");
  for (const [key, value] of Object.entries(attrs)) {
    el.setAttribute(key, value);
  }
  el.getBoundingClientRect = () => rect;
  return el;
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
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
      const callbacks = Array.from(pending.values());
      pending.clear();
      for (const callback of callbacks) callback();
    },
    pendingCount: () => pending.size,
  };
}

async function flushMicrotasks(): Promise<void> {
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 0);
  });
}

describe("rectsOverlap", () => {
  const target: OverlapRect = {
    left: 600,
    top: 80,
    right: 1100,
    bottom: 700,
    width: 500,
    height: 620,
  };

  it("detects intersecting rectangles", () => {
    expect(
      rectsOverlap(target, { left: 550, top: 100, right: 650, bottom: 200 }),
    ).toBe(true);
    expect(
      rectsOverlap(target, { left: 700, top: 200, right: 900, bottom: 400 }),
    ).toBe(true);
  });

  it("returns false for disjoint or edge-touching rectangles", () => {
    // Disjoint to the left (e.g. sidebar menu)
    expect(
      rectsOverlap(target, { left: 10, top: 100, right: 240, bottom: 400 }),
    ).toBe(false);
    // Touching left edge exactly
    expect(
      rectsOverlap(target, { left: 400, top: 100, right: 600, bottom: 400 }),
    ).toBe(false);
    // Touching bottom edge exactly (e.g. docked notice row below viewport)
    expect(
      rectsOverlap(target, { left: 600, top: 700, right: 1100, bottom: 744 }),
    ).toBe(false);
  });

  it("returns false for empty rectangles", () => {
    expect(
      rectsOverlap(target, {
        left: 700,
        top: 200,
        right: 700,
        bottom: 400,
        width: 0,
        height: 200,
      }),
    ).toBe(false);
    expect(
      rectsOverlap(
        { left: 600, top: 80, right: 600, bottom: 80, width: 0, height: 0 },
        { left: 500, top: 50, right: 900, bottom: 400 },
      ),
    ).toBe(false);
  });
});

describe("createBrowserOverlayCoordinator", () => {
  const targetRect = mockRect(600, 80, 500, 620);

  afterEach(() => {
    document.body.innerHTML = "";
  });

  it("leaves the live view untouched when overlays do not intersect its rect", async () => {
    const frames = createManualFrames();
    const captureScreenshot = vi.fn<() => Promise<BrowserScreenshotResult>>();
    const setVisible = vi.fn<(visible: boolean) => void>();
    const onPlaceholderChange =
      vi.fn<(p: BrowserOverlayPlaceholder | null) => void>();

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    // Sidebar menu far to the left of the browser viewport.
    const sidebarMenu = createOverlayElement(
      { role: "menu" },
      mockRect(16, 100, 220, 300),
    );
    document.body.appendChild(sidebarMenu);
    await flushMicrotasks();

    // Hidden overlapping dialog should also be ignored.
    const hiddenDialog = createOverlayElement(
      { role: "dialog", hidden: "" },
      mockRect(650, 120, 300, 200),
    );
    document.body.appendChild(hiddenDialog);
    await flushMicrotasks();

    expect(coordinator.isOverlapped()).toBe(false);
    expect(coordinator.getOverlapCount()).toBe(0);
    expect(captureScreenshot).not.toHaveBeenCalled();
    expect(setVisible).not.toHaveBeenCalled();
    expect(onPlaceholderChange).not.toHaveBeenCalled();

    coordinator.dispose();
  });

  it("captures still frame, paints placeholder, and hides live view one frame later", async () => {
    const frames = createManualFrames();
    const calls: string[] = [];
    const captureScreenshot = vi.fn(
      async (): Promise<BrowserScreenshotResult> => {
        calls.push("capture");
        return {
          status: "captured",
          dataUrl: "data:image/png;base64,AAA",
          width: 500,
          height: 620,
        };
      },
    );
    const setVisible = vi.fn((visible: boolean) => {
      calls.push(`setVisible:${visible}`);
    });
    const onPlaceholderChange = vi.fn((p: BrowserOverlayPlaceholder | null) => {
      calls.push(`placeholder:${p ? p.dataUrl : "null"}`);
    });

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    const dialog = createOverlayElement(
      { role: "dialog", "aria-label": "Details" },
      mockRect(720, 90, 320, 480),
    );
    document.body.appendChild(dialog);
    await flushMicrotasks();

    // After capture resolves, placeholder is rendered BEFORE native hide.
    expect(coordinator.isOverlapped()).toBe(true);
    expect(coordinator.getOverlapCount()).toBe(1);
    expect(calls).toEqual(["capture", "placeholder:data:image/png;base64,AAA"]);
    expect(setVisible).not.toHaveBeenCalled();

    // Next animation frame hides the live view.
    frames.flushAll();
    expect(calls).toEqual([
      "capture",
      "placeholder:data:image/png;base64,AAA",
      "setVisible:false",
    ]);

    // Dismissing restores the live view first, then clears the placeholder.
    dialog.remove();
    await flushMicrotasks();
    expect(coordinator.isOverlapped()).toBe(false);
    expect(calls).toEqual([
      "capture",
      "placeholder:data:image/png;base64,AAA",
      "setVisible:false",
      "setVisible:true",
      "placeholder:null",
    ]);

    coordinator.dispose();
  });

  it("handles nested overlapping controls and restores only after the final overlap ends", async () => {
    const frames = createManualFrames();
    const captureScreenshot = vi.fn(
      async (): Promise<BrowserScreenshotResult> => ({
        status: "captured",
        dataUrl: "data:image/png;base64,NESTED",
        width: 500,
        height: 620,
      }),
    );
    const setVisible = vi.fn();
    const onPlaceholderChange = vi.fn();

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    // 1. Open dialog over browser viewport.
    const dialog = createOverlayElement(
      { role: "dialog" },
      mockRect(620, 120, 400, 400),
    );
    document.body.appendChild(dialog);
    await flushMicrotasks();
    frames.flushAll();

    expect(coordinator.getOverlapCount()).toBe(1);
    expect(captureScreenshot).toHaveBeenCalledTimes(1);
    expect(setVisible).toHaveBeenCalledTimes(1);
    expect(setVisible).toHaveBeenLastCalledWith(false);

    // 2. Open nested menu portaled over the same viewport.
    const menu = createOverlayElement(
      { role: "menu" },
      mockRect(700, 180, 220, 160),
    );
    document.body.appendChild(menu);
    await flushMicrotasks();

    expect(coordinator.isOverlapped()).toBe(true);
    expect(coordinator.getOverlapCount()).toBe(2);
    // Must not re-capture or toggle visibility on nested overlap.
    expect(captureScreenshot).toHaveBeenCalledTimes(1);
    expect(setVisible).toHaveBeenCalledTimes(1);

    // 3. Open a tooltip as a third overlapping layer.
    const tooltip = createOverlayElement(
      { role: "tooltip", "data-slot": "tooltip-content" },
      mockRect(740, 160, 120, 28),
    );
    document.body.appendChild(tooltip);
    await flushMicrotasks();
    expect(coordinator.getOverlapCount()).toBe(3);

    // 4. Close menu and tooltip — dialog is still open, so live view stays hidden!
    menu.remove();
    tooltip.remove();
    await flushMicrotasks();
    expect(coordinator.isOverlapped()).toBe(true);
    expect(coordinator.getOverlapCount()).toBe(1);
    expect(setVisible).toHaveBeenCalledTimes(1);
    expect(onPlaceholderChange).toHaveBeenLastCalledWith({
      dataUrl: "data:image/png;base64,NESTED",
      width: 500,
      height: 620,
    });

    // 5. Close final dialog — live view restores now.
    dialog.remove();
    await flushMicrotasks();
    expect(coordinator.isOverlapped()).toBe(false);
    expect(coordinator.getOverlapCount()).toBe(0);
    expect(setVisible).toHaveBeenCalledTimes(2);
    expect(setVisible).toHaveBeenLastCalledWith(true);
    expect(onPlaceholderChange).toHaveBeenLastCalledWith(null);

    coordinator.dispose();
  });

  it("cancels in-flight capture and pending hide frame on rapid open/close", async () => {
    const frames = createManualFrames();
    const deferred = createDeferred<BrowserScreenshotResult>();
    const captureScreenshot = vi.fn(() => deferred.promise);
    const setVisible = vi.fn();
    const onPlaceholderChange = vi.fn();

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    // Open overlay, then close it before screenshot resolves.
    const toast = createOverlayElement(
      { "data-slot": "status-line" },
      mockRect(650, 620, 360, 44),
    );
    document.body.appendChild(toast);
    await flushMicrotasks();
    expect(captureScreenshot).toHaveBeenCalledTimes(1);

    toast.remove();
    await flushMicrotasks();

    // Resolving stale screenshot must not paint placeholder or hide live view.
    deferred.resolve({
      status: "captured",
      dataUrl: "data:image/png;base64,STALE",
      width: 500,
      height: 620,
    });
    await flushMicrotasks();
    frames.flushAll();

    expect(setVisible).not.toHaveBeenCalled();
    expect(onPlaceholderChange).toHaveBeenLastCalledWith(null);

    // Also test closing after screenshot resolves but before hide rAF fires.
    captureScreenshot.mockResolvedValueOnce({
      status: "captured",
      dataUrl: "data:image/png;base64,FAST",
      width: 500,
      height: 620,
    });
    const palette = createOverlayElement(
      { "data-slot": "command" },
      mockRect(620, 140, 440, 320),
    );
    document.body.appendChild(palette);
    await flushMicrotasks();
    expect(frames.pendingCount()).toBe(1);

    palette.remove();
    await flushMicrotasks();
    expect(frames.pendingCount()).toBe(0);
    frames.flushAll();

    expect(setVisible).not.toHaveBeenCalled();
    expect(onPlaceholderChange).toHaveBeenLastCalledWith(null);

    coordinator.dispose();
  });

  it("still hides the live view with a fallback placeholder when no snapshot comes back", async () => {
    const frames = createManualFrames();
    const captureScreenshot = vi.fn(
      async (): Promise<BrowserScreenshotResult> => ({
        status: "unavailable",
        message: "The page snapshot took too long.",
      }),
    );
    const setVisible = vi.fn();
    const onPlaceholderChange = vi.fn();

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    const overlay = createOverlayElement(
      { "data-paints-over-native-views": "" },
      mockRect(640, 100, 340, 500),
    );
    document.body.appendChild(overlay);
    await flushMicrotasks();
    frames.flushAll();

    expect(onPlaceholderChange).toHaveBeenCalledWith({
      dataUrl: null,
      width: 500,
      height: 620,
    });
    expect(setVisible).toHaveBeenCalledWith(false);

    coordinator.dispose();
  });

  it("disconnects observers and cancels pending frames on dispose", async () => {
    const frames = createManualFrames();
    const captureScreenshot = vi.fn(
      async (): Promise<BrowserScreenshotResult> => ({
        status: "captured",
        dataUrl: "data:image/png;base64,LIVE",
        width: 500,
        height: 620,
      }),
    );
    const setVisible = vi.fn();
    const onPlaceholderChange = vi.fn();

    const coordinator = createBrowserOverlayCoordinator({
      getTargetRect: () => targetRect,
      captureScreenshot,
      setVisible,
      onPlaceholderChange,
      scheduleFrame: frames.scheduleFrame,
      cancelFrame: frames.cancelFrame,
    });

    coordinator.dispose();

    const dialog = createOverlayElement(
      { role: "dialog" },
      mockRect(620, 100, 300, 300),
    );
    document.body.appendChild(dialog);
    await flushMicrotasks();
    frames.flushAll();

    expect(captureScreenshot).not.toHaveBeenCalled();
    expect(setVisible).not.toHaveBeenCalled();
  });
});
