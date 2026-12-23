// @vitest-environment jsdom
import { StrictMode } from "react";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { WindowBar } from "./WindowBar";

const win = vi.hoisted(() => ({
  isDecorated: vi.fn(async () => false),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
  minimize: vi.fn(async () => {}),
  toggleMaximize: vi.fn(async () => {}),
  close: vi.fn(async () => {}),
}));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));

afterEach(() => {
  cleanup();
  delete document.documentElement.dataset.windowBar;
  delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

test("keeps a pre-reserved Windows bar immediately on first React render", () => {
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  document.documentElement.dataset.windowBar = "";
  const { container } = render(<WindowBar />);
  expect(container.querySelector(".window-bar")).not.toBeNull();
  expect(screen.getByRole("button", { name: "Close" })).toBeTruthy();
});

test("keeps pre-reserved data-window-bar under StrictMode before isDecorated settles", () => {
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  document.documentElement.dataset.windowBar = "";
  win.isDecorated.mockImplementationOnce(() => new Promise<boolean>(() => {}));
  const { container } = render(
    <StrictMode>
      <WindowBar />
    </StrictMode>,
  );
  expect(document.documentElement.hasAttribute("data-window-bar")).toBe(true);
  expect(container.querySelector(".window-bar")).not.toBeNull();
});

test("an undecorated window gets the app's title bar with its three controls", async () => {
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  const { container } = render(<WindowBar />);
  (await screen.findByRole("button", { name: "Close" })).click();
  expect(win.close).toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "Minimize" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Maximize" })).toBeTruthy();
  // The bar itself is the drag handle, and the shell makes room for it.
  expect(container.querySelector("[data-tauri-drag-region]")).not.toBeNull();
  expect(document.documentElement.hasAttribute("data-window-bar")).toBe(true);
});

test("marks document-bar inside main-content as a drag region and caption owner when intersecting", () => {
  (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  document.documentElement.dataset.windowBar = "";
  const original = globalThis.IntersectionObserver;
  let notify: IntersectionObserverCallback | undefined;
  const observe = vi.fn();
  const disconnect = vi.fn();
  const unobserve = vi.fn();
  globalThis.IntersectionObserver = class {
    constructor(callback: IntersectionObserverCallback) {
      notify = callback;
    }
    observe = observe;
    disconnect = disconnect;
    unobserve = unobserve;
    takeRecords = () => [];
    root = null;
    rootMargin = "";
    thresholds = [];
  } as unknown as typeof IntersectionObserver;
  const main = document.createElement("main");
  main.id = "main-content";
  const docBar = document.createElement("header");
  docBar.className = "document-bar";
  main.append(docBar);
  document.body.append(main);
  try {
    const { unmount } = render(<WindowBar />);
    expect(docBar.hasAttribute("data-tauri-drag-region")).toBe(true);
    expect(observe).toHaveBeenCalledWith(docBar);
    notify?.(
      [
        {
          target: docBar,
          isIntersecting: true,
        } as unknown as IntersectionObserverEntry,
      ],
      {} as IntersectionObserver,
    );
    expect(docBar.hasAttribute("data-window-caption")).toBe(true);
    unmount();
    expect(docBar.hasAttribute("data-window-caption")).toBe(false);
    expect(docBar.hasAttribute("data-tauri-drag-region")).toBe(false);
  } finally {
    main.remove();
    globalThis.IntersectionObserver = original;
  }
});

test("a window with its native bar, or no desktop shell, gets nothing", () => {
  const { container } = render(<WindowBar />);
  expect(container.firstChild).toBeNull();
});
