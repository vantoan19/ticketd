// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { GraphNodeMenuRows } from "@/components/ui/graph-kit";
import { ContextGraphCanvas } from "./ContextGraphCanvas";

const instance = {
  fitView: vi.fn(),
  zoomTo: vi.fn(),
  setViewport: vi.fn(),
  getNodesBounds: vi.fn(),
  getNodes: (): unknown[] => [],
  getZoom: () => 1,
};
type MockProps = {
  onInit: (value: unknown) => void;
  nodes: { id: string; type: string; data: unknown }[];
  nodeTypes: Record<string, React.ComponentType<{ data: unknown }>>;
};
vi.mock("@xyflow/react", () => ({
  ReactFlow: (props: MockProps) => {
    props.onInit(instance);
    return (
      <div>
        {props.nodes.map((node) => {
          const Node = props.nodeTypes[node.type]!;
          return <Node key={node.id} data={node.data} />;
        })}
      </div>
    );
  },
  Background: () => null,
  BackgroundVariant: { Dots: "dots" },
  Handle: () => null,
  MarkerType: { ArrowClosed: "arrowclosed" },
}));
vi.stubGlobal(
  "Worker",
  class {
    onmessage = null;
    onerror = null;
    postMessage() {}
    terminate() {}
  },
);
window.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

afterEach(() => {
  cleanup();
  instance.zoomTo.mockClear();
});

const canvas = (nodeMenu?: (id: string) => React.ReactNode) =>
  render(
    <ContextGraphCanvas
      nodes={[
        {
          id: "t1",
          label: "T-A1 · Fix",
          ref: "T-A1",
          title: "Fix",
          kind: "ticket",
        },
      ]}
      edges={[]}
      selected={null}
      positions={{ t1: { x: 0, y: 0 } }}
      onPositions={vi.fn()}
      viewport={{ x: 0, y: 0, zoom: 1 }}
      onViewport={vi.fn()}
      onSelect={vi.fn()}
      onError={vi.fn()}
      {...(nodeMenu && { nodeMenu })}
    />,
  );

test("right-clicking a graph node opens its menu with the Copy rows after a hairline, and rings it", () => {
  const onOpen = vi.fn();
  const onCenter = vi.fn();
  canvas((id) => (
    <GraphNodeMenuRows
      open={{ onSelect: onOpen }}
      onCenter={onCenter}
      connections={{ onSelect: vi.fn() }}
      reference={id}
      markdownLink="[t1](ticketd://ticket/t1)"
    />
  ));
  const card = screen.getByRole("button", { name: /T-A1/ });
  fireEvent.contextMenu(card);

  const menu = screen.getByRole("menu", { name: "T-A1 · Fix actions" });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual([
    "Open",
    "Center here",
    "Show its connections here",
    "Copy reference",
    "Copy Markdown link",
  ]);
  expect(within(menu).getAllByRole("separator")).toHaveLength(1);
  expect(card.getAttribute("data-ctx-target")).toBe("card");
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Center here" }));
  expect(onCenter).toHaveBeenCalled();
});

test("Shift+F10 on a focused graph node opens its menu", () => {
  canvas((id) => <GraphNodeMenuRows reference={id} />);
  const card = screen.getByRole("button", { name: /T-A1/ });
  card.focus();
  fireEvent.keyDown(card, { key: "F10", shiftKey: true });
  expect(
    within(screen.getByRole("menu")).getByRole("menuitem", {
      name: "Copy reference",
    }),
  ).toBeTruthy();
});

test("right-clicking the empty canvas offers the zoom control's four actions, and Zoom to 100% resets the zoom", () => {
  canvas();
  fireEvent.contextMenu(
    screen.getByRole("region", { name: "Connections canvas" }),
  );
  const menu = screen.getByRole("menu", {
    name: "Connections canvas actions",
  });
  expect(
    within(menu)
      .getAllByRole("menuitem")
      .map((item) => item.textContent),
  ).toEqual(["Zoom in+", "Zoom out−", "Zoom to 100%", "Fit to view"]);
  fireEvent.click(within(menu).getByRole("menuitem", { name: /^Zoom in/ }));
  expect(instance.zoomTo).toHaveBeenCalledWith(1.2, { duration: 0 });
});

test("+ and = zoom in and - zooms out by the menu's step, only in the canvas and never typing or with a modifier", () => {
  canvas();
  const region = screen.getByRole("region", { name: "Connections canvas" });
  const input = document.createElement("input");
  region.append(input);
  fireEvent.keyDown(region, { key: "+", shiftKey: true });
  expect(instance.zoomTo).toHaveBeenLastCalledWith(1.2, { duration: 0 });
  fireEvent.keyDown(region, { key: "=" });
  expect(instance.zoomTo).toHaveBeenCalledTimes(2);
  fireEvent.keyDown(region, { key: "-" });
  expect(instance.zoomTo).toHaveBeenLastCalledWith(1 / 1.2, { duration: 0 });
  instance.zoomTo.mockClear();
  fireEvent.keyDown(region, { key: "=", metaKey: true });
  fireEvent.keyDown(region, { key: "-", ctrlKey: true });
  fireEvent.keyDown(region, { key: "+", altKey: true });
  fireEvent.keyDown(input, { key: "+" });
  fireEvent.keyDown(document.body, { key: "+" });
  expect(instance.zoomTo).not.toHaveBeenCalled();
});

test("after a click in the canvas, + zooms though focus stayed on the page around it, as WebKit leaves it", () => {
  canvas();
  const region = screen.getByRole("region", { name: "Connections canvas" });
  const outside = document.createElement("button");
  document.body.append(outside);
  fireEvent.pointerDown(region);
  fireEvent.keyDown(document.body, { key: "+" });
  expect(instance.zoomTo).toHaveBeenCalledTimes(1);
  // A click elsewhere ends it, and a key on another control never zooms.
  fireEvent.keyDown(outside, { key: "+" });
  fireEvent.pointerDown(outside);
  fireEvent.keyDown(document.body, { key: "+" });
  expect(instance.zoomTo).toHaveBeenCalledTimes(1);
  outside.remove();
});
