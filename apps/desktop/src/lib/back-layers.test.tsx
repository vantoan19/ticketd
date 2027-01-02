// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Kept } from "@/components/layout/Kept";
import { TooltipProvider } from "@/components/ui/tooltip";
import {
  createOwnerTabsRegistry,
  MainObjectTabsPanel,
  MainObjectTabsProvider,
} from "@/features/tabs";
import { Visibility } from "@/lib/workspace-reads/Visibility";
import { TestReads } from "@/lib/workspace-reads/testing";
import { closeBackLayer, useBackLayer } from "./back-layers";

window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
Element.prototype.scrollIntoView ??= () => {};

afterEach(() => {
  cleanup();
  localStorage.clear();
});

/** A view with something open that Back would close. */
function Open({ close }: { close: () => void }) {
  useBackLayer(true, close);
  return null;
}

test("A tab that is not shown takes no Back, and takes it again once it is", () => {
  const owner = { kind: "ticket" as const, id: "T-1" };
  const registry = createOwnerTabsRegistry();
  const store = registry.forOwner(owner);
  const closed = vi.fn<(path: string) => void>();
  render(
    <TestReads>
      <TooltipProvider>
        <MainObjectTabsProvider
          registry={registry}
          extensions={{
            stageRenderers: {
              file: ({ tab }) => (
                <Open
                  close={() => closed(tab.kind === "file" ? tab.path : "")}
                />
              ),
            },
          }}
        >
          <MainObjectTabsPanel
            owner={owner}
            store={store}
            open
            width={640}
            canvasWidth={1280}
            expanded={false}
            onWidthChange={() => {}}
            onToggleExpand={() => {}}
            onOpenPanel={() => {}}
          />
        </MainObjectTabsProvider>
      </TooltipProvider>
    </TestReads>,
  );
  const open = (path: string) =>
    act(() => {
      store.open({ kind: "file", path, title: path });
      store.keep(store.snapshot().active!);
    });
  open("first");
  const first = store.snapshot().active!;
  open("second");

  expect(closeBackLayer()).toBe(true);
  expect(closed).toHaveBeenLastCalledWith("second");
  act(() => store.select(first));
  expect(closeBackLayer()).toBe(true);
  expect(closed).toHaveBeenLastCalledWith("first");
});

test.each([
  [
    "a kept page",
    (shown: boolean, close: () => void) => (
      <Kept shown={shown}>
        <Open close={close} />
      </Kept>
    ),
  ],
  [
    "a hidden workspace",
    (shown: boolean, close: () => void) => (
      <Visibility hidden={!shown}>
        <Open close={close} />
      </Visibility>
    ),
  ],
])("What is open in %s out of sight takes no Back", (_, view) => {
  const close = vi.fn();
  const screen = render(view(true, close));
  screen.rerender(view(false, close));
  expect(closeBackLayer()).toBe(false);
  expect(close).not.toHaveBeenCalled();
  screen.rerender(view(true, close));
  expect(closeBackLayer()).toBe(true);
});
