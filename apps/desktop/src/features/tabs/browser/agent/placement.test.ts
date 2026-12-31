import { describe, expect, it, vi } from "vitest";
import { createOwnerTabsRegistry } from "../../owner-tabs";
import { browser } from "./fake-client";
import { placeAgentBrowsers } from "./placement";

function memory(): Storage {
  const items = new Map<string, string>();
  return {
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => void items.set(key, value),
    removeItem: (key) => void items.delete(key),
    clear: () => items.clear(),
    key: () => null,
    length: 0,
  };
}

function setup() {
  const storage = memory();
  const registry = createOwnerTabsRegistry({ storage });
  const store = registry.forOwner({ kind: "chat", id: "c1" });
  const openPanel = vi.fn();
  const place = (
    list: ReturnType<typeof browser>[],
    { mayOpen = true, panelShown = false } = {},
  ) =>
    placeAgentBrowsers(store, list, {
      harness: { id: "codex", name: "Codex" },
      mayOpen,
      panelShown,
      openPanel,
    });
  const ids = () =>
    store
      .snapshot()
      .open.map((tab) => (tab.kind === "agent-browser" ? tab.browserId : ""));
  const active = () =>
    store.snapshot().open.find((tab) => tab.key === store.snapshot().active);
  return { storage, store, openPanel, place, ids, active };
}

describe("the tab of an agent's browser", () => {
  it("opens the closed panel, and goes behind a tab that is in front", () => {
    const { store, openPanel, place, ids, active } = setup();
    place([browser()]);
    expect(openPanel).toHaveBeenCalledTimes(1);
    expect(active()).toMatchObject({ browserId: "b1", preview: false });

    place([browser(), browser({ id: "b2", agent: "nova" })], {
      panelShown: true,
    });
    expect(ids()).toEqual(["b1", "b2"]);
    expect(active()).toMatchObject({ browserId: "b1" });
    expect(store.snapshot().open).toHaveLength(2);
    expect(openPanel).toHaveBeenCalledTimes(1);
  });

  it("opens nothing for a browser that only waits, until it opens", () => {
    const { openPanel, place, ids } = setup();
    place([browser({ stage: "queued" })]);
    expect(ids()).toEqual([]);
    expect(openPanel).not.toHaveBeenCalled();

    place([browser({ stage: "opening" })]);
    expect(ids()).toEqual(["b1"]);
    expect(openPanel).toHaveBeenCalledTimes(1);
  });

  it("waits behind where the panel would cover the Chat", () => {
    const { store, openPanel, place, ids } = setup();
    place([browser()], { mayOpen: false });
    expect(ids()).toEqual(["b1"]);
    expect(openPanel).not.toHaveBeenCalled();
    expect(store.snapshot().panelOpen).toBe(false);
  });

  it("stays closed once the person closed it, and is never saved", () => {
    const { storage, store, place, ids } = setup();
    place([browser()]);
    const again = createOwnerTabsRegistry({ storage });
    expect(again.forOwner({ kind: "chat", id: "c1" }).snapshot().open).toEqual(
      [],
    );

    store.close(store.snapshot().open[0]!.key);
    place([browser({ title: "Another page" })]);
    expect(ids()).toEqual([]);
  });

  it("gives the ended tab's place to the agent's next browser", () => {
    const { place, ids, active } = setup();
    const ended = browser({ stage: { ended: "closed" } });
    place([browser(), browser({ id: "n1", agent: "nova" })]);
    place(
      [ended, browser({ id: "n1", agent: "nova" }), browser({ id: "b2" })],
      {
        panelShown: true,
      },
    );
    expect(ids()).toEqual(["b2", "n1"]);
    expect(active()).toMatchObject({ browserId: "b2" });
  });

  it("opens nothing for a browser that ended before the Chat was on screen", () => {
    const { place, ids } = setup();
    place([browser({ stage: { ended: "turn_over" } })]);
    expect(ids()).toEqual([]);
  });
});
