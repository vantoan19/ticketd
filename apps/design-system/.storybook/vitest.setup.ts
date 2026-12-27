import "@/test/setup";

// jsdom has no layout engine. The resizable panels observe their host on mount.
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};
