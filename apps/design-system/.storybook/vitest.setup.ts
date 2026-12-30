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

// Unmount stories first so settling lazy imports cannot mount nested lazy
// children, then drain any in-flight dynamic imports and React scheduler tasks
// before jsdom tears down `window`.
afterEach(async () => {
  cleanup();
  await vi.dynamicImportSettled();
  cleanup();
  await new Promise<void>((resolve) => {
    setTimeout(resolve, 0);
  });
  await new Promise<void>((resolve) => {
    setImmediate(resolve);
  });
});
