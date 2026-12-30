import { cleanup } from "@testing-library/react";
import { afterEach, vi } from "vitest";
import "@/test/setup";

// jsdom has no layout engine. The resizable panels observe their host on mount.
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

// Stories that render lazy-loaded views can settle dynamic imports or React
// scheduler callbacks right as jsdom tears down; flush both while `window` exists.
afterEach(async () => {
  await vi.dynamicImportSettled();
  cleanup();
  await new Promise<void>((resolve) => {
    setImmediate(resolve);
  });
});
