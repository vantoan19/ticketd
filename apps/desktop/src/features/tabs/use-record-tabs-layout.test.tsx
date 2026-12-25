// @vitest-environment jsdom

import { act, cleanup, render, screen } from "@testing-library/react";
import { useRef, useSyncExternalStore } from "react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import {
  createOwnerTabsRegistry,
  type OwnerTabs,
  type OwnerTabsRegistry,
} from "./owner-tabs";
import {
  useRecordTabsLayout,
  useTabsPanelShown,
} from "./use-record-tabs-layout";

beforeEach(() => localStorage.clear());
afterEach(cleanup);

const NARROW = 700;
const WIDE = 1440;

type Props = {
  registry: OwnerTabsRegistry;
  store: OwnerTabs | null;
  width: number;
};

/** A record page as TicketDetails and the Plan page lay it out. */
function RecordPage({ registry, store, width }: Props) {
  const panel = useSyncExternalStore(
    registry.subscribePanel,
    registry.panelSnapshot,
  );
  const main = useRef<HTMLDivElement>(null);
  const layout = useRecordTabsLayout({
    store,
    open: store !== null && panel.open,
    canvasWidth: width,
    panelWidth: panel.width,
    mainRef: main,
    closePanel: () => registry.setPanelOpen(false),
  });
  return (
    <div onFocusCapture={layout.rememberFocus}>
      <div ref={main} inert={layout.expanded || undefined}>
        <button type="button" aria-label="Tabs" />
      </div>
      {layout.open && (
        <aside data-tabs-panel="">
          <button type="button">New tab</button>
        </aside>
      )}
    </div>
  );
}

function setup({ open = false, width = NARROW } = {}) {
  const registry = createOwnerTabsRegistry();
  const first = registry.forOwner({ kind: "ticket", id: "T-1" });
  const second = registry.forOwner({ kind: "ticket", id: "T-2" });
  registry.setPanelOpen(open);
  const view = render(
    <RecordPage registry={registry} store={first} width={width} />,
  );
  return {
    registry,
    first,
    second,
    show: (store: OwnerTabs | null, nextWidth = width) =>
      view.rerender(
        <RecordPage registry={registry} store={store} width={nextWidth} />,
      ),
  };
}

function openTab(store: OwnerTabs, id = "T-9") {
  store.open({
    kind: "record",
    recordKind: "ticket",
    id,
    reference: id,
    title: id,
  });
}

const tabsShow = () => screen.queryByText("New tab") !== null;

describe("Tabs where only one pane fits", () => {
  test("a record opens on itself, even when it has tabs", () => {
    const { registry, first, second, show } = setup();
    act(() => openTab(first));
    expect(tabsShow()).toBe(true);
    show(second);
    expect(tabsShow()).toBe(false);
    expect(registry.panelSnapshot().open).toBe(false);

    act(() => openTab(second));
    expect(tabsShow()).toBe(true);
    show(first);
    expect(tabsShow()).toBe(false);
    act(() => registry.setPanelOpen(true));
    expect(tabsShow()).toBe(true);
  });

  test("a record opens on itself after a restart, once its width is known", () => {
    act(() =>
      openTab(
        createOwnerTabsRegistry().forOwner({ kind: "ticket", id: "T-1" }),
      ),
    );
    const { first, show } = setup({ open: true, width: 0 });
    expect(first.snapshot().open).toHaveLength(1);
    show(first, NARROW);
    expect(tabsShow()).toBe(false);
  });

  test("a tab opened for a record on the way shows", () => {
    const { second, show } = setup();
    act(() => openTab(second));
    show(second);
    expect(tabsShow()).toBe(true);
  });

  test("an empty panel stays when the person opens it on the record", () => {
    const { registry } = setup();
    act(() => registry.setPanelOpen(true));
    expect(tabsShow()).toBe(true);
  });

  test("a record that comes back on screen opens on itself", () => {
    const { registry, first, show } = setup();
    act(() => openTab(first));
    show(null);
    show(first);
    expect(tabsShow()).toBe(false);
    expect(registry.panelSnapshot().open).toBe(false);
  });
});

describe("Tabs where both panes fit", () => {
  test("the panel stays open from one record to the next", () => {
    const { first, second, show } = setup({ width: WIDE });
    act(() => openTab(first));
    show(second);
    expect(tabsShow()).toBe(true);
  });

  test("narrowing the window keeps a tab in view", () => {
    const { first, show } = setup({ width: WIDE });
    act(() => openTab(first));
    show(first, NARROW);
    expect(tabsShow()).toBe(true);
  });

  test("narrowing the window closes an empty panel and keeps focus on the record", () => {
    const { registry, first, show } = setup({ width: WIDE });
    act(() => registry.setPanelOpen(true));
    act(() => screen.getByText("New tab").focus());
    show(first, NARROW);
    expect(tabsShow()).toBe(false);
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "Tabs" }),
    );
  });
});

test("a Chat arrives on its tabs, but never on an empty panel", () => {
  const registry = createOwnerTabsRegistry();
  const withTabs = registry.forOwner({ kind: "chat", id: "chat-1" });
  const empty = registry.forOwner({ kind: "chat", id: "chat-2" });
  openTab(withTabs);
  function ChatPage({ store }: { store: OwnerTabs }) {
    const panel = useSyncExternalStore(
      registry.subscribePanel,
      registry.panelSnapshot,
    );
    const { shown } = useTabsPanelShown({
      store,
      open: panel.open,
      canvasWidth: NARROW,
      panelWidth: panel.width,
      arriveOnTabs: true,
      closePanel: () => registry.setPanelOpen(false),
    });
    return shown && <span>New tab</span>;
  }
  const view = render(<ChatPage store={withTabs} />);
  expect(tabsShow()).toBe(true);
  view.rerender(<ChatPage store={empty} />);
  expect(tabsShow()).toBe(false);
});
