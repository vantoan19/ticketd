// @vitest-environment jsdom

import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test } from "vitest";
import { createOwnerTabsRegistry, type OwnerTabs } from "./owner-tabs";
import { useCloseEmptyTabsInSinglePane } from "./use-record-tabs-layout";

beforeEach(() => localStorage.clear());
afterEach(cleanup);

type Props = { store: OwnerTabs | null; fitsOne: boolean };

function setup(initial: { open: boolean; fitsOne: boolean }) {
  const registry = createOwnerTabsRegistry();
  const ticket = registry.forOwner({ kind: "ticket", id: "T-1" });
  const plan = registry.forOwner({ kind: "plan", id: "plan-1" });
  registry.setPanelOpen(initial.open);
  const { rerender } = renderHook(
    ({ store, fitsOne }: Props) => {
      const open = store !== null && registry.panelSnapshot().open;
      useCloseEmptyTabsInSinglePane({
        store,
        open,
        empty: (store?.snapshot().open.length ?? 0) === 0,
        singlePane: open && fitsOne,
        closePanel: () => registry.setPanelOpen(false),
      });
    },
    { initialProps: { store: ticket, fitsOne: initial.fitsOne } as Props },
  );
  return {
    registry,
    ticket,
    plan,
    show: (store: OwnerTabs | null, fitsOne = true) =>
      rerender({ store, fitsOne }),
    isOpen: () => registry.panelSnapshot().open,
  };
}

describe("an empty Tabs panel where only one pane fits", () => {
  test("stays when the person opens it there, and closes on the next record", () => {
    const { registry, ticket, plan, show, isOpen } = setup({
      open: false,
      fitsOne: true,
    });
    registry.setPanelOpen(true);
    show(ticket);
    expect(isOpen()).toBe(true);
    show(plan);
    expect(isOpen()).toBe(false);
  });

  test("closes when it was left open before a restart", () => {
    const { ticket, show, isOpen } = setup({ open: true, fitsOne: false });
    expect(isOpen()).toBe(true);
    show(ticket, true);
    expect(isOpen()).toBe(false);
  });

  test("closes on the way back to the same record", () => {
    const { registry, ticket, show, isOpen } = setup({
      open: false,
      fitsOne: true,
    });
    show(null);
    registry.setPanelOpen(true);
    show(ticket);
    expect(isOpen()).toBe(false);
  });

  test("a record with tabs keeps its panel", () => {
    const { registry, plan, show, isOpen } = setup({
      open: false,
      fitsOne: true,
    });
    plan.open({
      kind: "record",
      recordKind: "ticket",
      id: "T-2",
      reference: "T-2",
      title: "T-2",
    });
    registry.setPanelOpen(true);
    show(plan);
    expect(isOpen()).toBe(true);
  });

  test("the panel stays beside the record where both fit", () => {
    const { plan, show, isOpen } = setup({ open: true, fitsOne: false });
    show(plan, false);
    expect(isOpen()).toBe(true);
  });
});
