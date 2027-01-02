// @vitest-environment jsdom
import { expect, test } from "vitest";
import source from "../../../src-tauri/src/html_preview/bridge.js?raw";

/** A report still loading, seen through the bridge's own globals. */
function openReport() {
  const listeners = new Map<string, ((event: object) => void)[]>();
  const metrics: number[] = [];
  const frames: (() => void)[] = [];
  const parent = {
    postMessage: (message: { type: string; width: number }) => {
      if (message.type === "metrics") metrics.push(message.width);
    },
  };
  const window = {
    parent,
    top: parent,
    innerWidth: 668,
    addEventListener: (type: string, listener: (event: object) => void) =>
      listeners.set(type, [...(listeners.get(type) ?? []), listener]),
  };
  // Without its style sheet the pictures count with their own size.
  const root = { scrollWidth: 1448, scrollHeight: 900, clientWidth: 668 };
  const document = { documentElement: root, readyState: "loading" };
  const Observer = class {
    observe() {}
    disconnect() {}
  };
  const globals = {
    window,
    document,
    location: { pathname: "/elsewhere" },
    history: { pushState() {}, replaceState() {} },
    matchMedia: () => ({ addEventListener() {} }),
    ResizeObserver: Observer,
    MutationObserver: Observer,
    previewPicker: () => ({}),
    requestAnimationFrame: (callback: () => void) => frames.push(callback),
    cancelAnimationFrame: (id: number) => (frames[id - 1] = () => {}),
  };
  new Function(
    ...Object.keys(globals),
    `${source}\nstartHtmlPreviewBridge({ nonce: "n", parentOrigin: "app", scope: "/p/" });`,
  )(...Object.values(globals));
  const emit = (type: string, event: object = {}) =>
    listeners.get(type)?.forEach((listener) => listener(event));
  return {
    metrics,
    measure: () =>
      emit("message", {
        source: parent,
        origin: "app",
        data: { type: "measure-layout", nonce: "n" },
      }),
    styleSheetsArrive: () => (root.scrollWidth = 668),
    drawFrame: () => frames.splice(0).forEach((frame) => frame()),
    load() {
      document.readyState = "complete";
      emit("load");
    },
  };
}

test.each(["drawFrame", "load"] as const)(
  "a measurement asked for before the first frame is answered at %s",
  (event) => {
    const report = openReport();
    report.measure();
    report.measure();
    expect(report.metrics).toEqual([]);

    report.styleSheetsArrive();
    report[event]();

    expect(report.metrics).toEqual([668]);
  },
);

test.each(["drawFrame", "load"] as const)(
  "a measurement asked for after %s is answered at once, even if unchanged",
  (event) => {
    const report = openReport();
    report.styleSheetsArrive();
    report[event]();

    report.measure();

    expect(report.metrics).toEqual([668, 668]);
  },
);

test.each([true, false])(
  "a Design's page, unlike a report, has no way to WebRTC (%s)",
  (destinations) => {
    const connection = class {};
    const window: Record<string, unknown> = {
      RTCPeerConnection: connection,
      webkitRTCPeerConnection: connection,
    };
    // A frame nested in the page: the bridge does nothing else there.
    window.parent = window;
    new Function(
      "window",
      `${source}\nstartHtmlPreviewBridge({ destinations: ${destinations} });`,
    )(window);

    expect("RTCPeerConnection" in window).toBe(!destinations);
    expect("webkitRTCPeerConnection" in window).toBe(!destinations);
  },
);
