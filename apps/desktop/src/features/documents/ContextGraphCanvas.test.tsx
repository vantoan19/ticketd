// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import type { ReactFlowInstance, ReactFlowProps } from "@xyflow/react";
import { useEffect } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { client, type ContextGraph as Graph } from "@/lib/api/client";
import { TestReads } from "@/lib/workspace-reads/testing";
import { ContextGraph } from "./ContextGraph";
import { ContextGraphCanvas } from "./ContextGraphCanvas";
import { layoutContextGraph, type LayoutRequest } from "./context-layout";
import * as routing from "./edge-routing";

let flow: ReactFlowProps;
const instance = {
  fitView: vi.fn(),
  zoomTo: vi.fn(),
  setViewport: vi.fn(),
  getNodesBounds: vi.fn(),
  getNodes: (): unknown[] => [],
  getZoom: () => 1,
};
vi.mock("@xyflow/react", () => ({
  ReactFlow: (props: ReactFlowProps) => {
    flow = props;
    const { onInit } = props;
    useEffect(() => {
      onInit?.(instance as unknown as ReactFlowInstance);
    }, [onInit]);
    return <div>Canvas</div>;
  },
  Background: () => null,
  BackgroundVariant: { Dots: "dots" },
  Handle: () => null,
  MarkerType: { ArrowClosed: "arrowclosed" },
}));
vi.mock("@/lib/api/client", () => ({
  client: { contextGraphExpanded: vi.fn() },
}));

test.each([11, 31])(
  "panning and selecting in a %i-ticket item graph reuse the existing paths",
  async (count) => {
    const nodes: Graph["nodes"] = Array.from({ length: count }, (_, i) => ({
      id: `item-${i}`,
      kind: "ticket",
      label: `Ticket ${i}`,
      state: "Todo",
      trashed: false,
      activity_detail: false,
    }));
    const edges: Graph["edges"] = nodes.slice(1).map(({ id }) => ({
      source: "item-0",
      target: id,
      kind: "related",
      explanation: null,
    }));
    const graph: Graph = {
      center: "item-0",
      nodes,
      edges,
      omitted: false,
      omitted_groups: [],
      continuations: [],
      hidden_details: false,
      max_nodes: 100,
      max_edges: 300,
      max_work: 800,
    };
    vi.mocked(client.contextGraphExpanded).mockResolvedValue(graph);
    const layout = vi.fn(layoutContextGraph);
    vi.stubGlobal(
      "Worker",
      class {
        onmessage?: (event: {
          data: {
            id: number;
            positions: ReturnType<typeof layoutContextGraph>;
          };
        }) => void;
        postMessage({ id, request }: { id: number; request: LayoutRequest }) {
          this.onmessage?.({ data: { id, positions: layout(request) } });
        }
        terminate() {}
      },
    );
    const route = vi.spyOn(routing, "routePaths");
    render(
      <TestReads>
        <ContextGraph origin="item-0" onBack={vi.fn()} onOpen={vi.fn()} />
      </TestReads>,
    );
    if (count > 12) {
      await screen.findByRole("radio", { name: "List", checked: true });
      fireEvent.click(screen.getByRole("radio", { name: "Graph" }));
    }
    const paths = () =>
      flow.edges?.map(
        (edge) => (edge.data?.route as routing.Route | undefined)?.points,
      );
    await waitFor(() =>
      expect(paths()?.filter(Boolean)).toHaveLength(edges.length),
    );
    const initial = paths();
    route.mockClear();
    layout.mockClear();
    for (let step = 1; step <= 20; step++) {
      const viewport = { x: -step * 15, y: step * 5, zoom: 1 };
      act(() => flow.onViewportChange?.(viewport));
      expect(flow.viewport).toEqual(viewport);
      expect(paths()).toEqual(initial);
    }
    act(() => flow.onNodeClick?.({} as React.MouseEvent, flow.nodes![1]!));
    expect(
      flow.nodes?.filter((node) => node.selected).map((node) => node.id),
    ).toEqual(["item-1"]);
    expect(flow.edges?.flatMap((edge) => edge.label ?? [])).toEqual([
      "related",
    ]);
    expect(paths()).toEqual(initial);
    expect(layout).not.toHaveBeenCalled();
    expect(route.mock.calls.length).toBe(0);

    act(() =>
      flow.onNodesChange?.([
        {
          id: "item-1",
          type: "dimensions",
          dimensions: { width: 280, height: 160 },
        },
      ]),
    );
    expect(paths()?.[0]).not.toEqual(initial?.[0]);
    expect(layout).not.toHaveBeenCalled();

    // The 31-ticket star is already at the map limit. Its expansion
    // adds a relationship between existing cards.
    const added =
      count === 11
        ? { ...nodes[0]!, id: "added", label: "New ticket" }
        : nodes[2]!;
    vi.mocked(client.contextGraphExpanded).mockResolvedValue({
      ...graph,
      nodes: count === 11 ? [...nodes, added] : nodes,
      edges: [...edges, { ...edges[0]!, source: "item-1", target: added.id }],
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Show its connections here" }),
    );
    await waitFor(() =>
      expect(paths()?.filter(Boolean)).toHaveLength(edges.length + 1),
    );
    expect(layout).toHaveBeenCalledTimes(1);
    expect(flow.edges?.at(-1)).toMatchObject({
      target: added.id,
      label: "related",
    });
  },
);

test("metadata refresh keeps layout and stale worker results are ignored", () => {
  const workers: {
    onmessage: ((event: MessageEvent) => void) | null;
    postMessage: ReturnType<typeof vi.fn>;
    terminate: ReturnType<typeof vi.fn>;
  }[] = [];
  class FakeWorker {
    onmessage: ((event: MessageEvent) => void) | null = null;
    onerror = null;
    postMessage = vi.fn();
    terminate = vi.fn();
    constructor() {
      workers.push(this);
    }
  }
  vi.stubGlobal("Worker", FakeWorker);
  const onPositions = vi.fn();
  const base = {
    edges: [],
    selected: null,
    positions: {},
    onPositions,
    viewport: { x: 0, y: 0, zoom: 1 },
    onViewport: vi.fn(),
    onSelect: vi.fn(),
    onError: vi.fn(),
  };
  const view = render(
    <ContextGraphCanvas {...base} nodes={[{ id: "a", label: "Old" }]} />,
  );
  expect(workers).toHaveLength(1);
  view.rerender(
    <ContextGraphCanvas {...base} nodes={[{ id: "a", label: "Updated" }]} />,
  );
  expect(workers).toHaveLength(1);
  view.rerender(
    <ContextGraphCanvas
      {...base}
      nodes={[
        { id: "a", label: "Updated" },
        { id: "b", label: "B" },
      ]}
    />,
  );
  expect(workers).toHaveLength(2);
  const firstId = workers[0]!.postMessage.mock.calls[0]![0].id;
  const secondId = workers[1]!.postMessage.mock.calls[0]![0].id;
  act(() =>
    workers[0]!.onmessage?.({
      data: { id: firstId, positions: { a: { x: 1, y: 1 } } },
    } as MessageEvent),
  );
  expect(onPositions).not.toHaveBeenCalled();
  act(() =>
    workers[1]!.onmessage?.({
      data: { id: secondId, positions: { a: { x: 2, y: 2 } } },
    } as MessageEvent),
  );
  expect(onPositions).toHaveBeenCalledWith({ a: { x: 2, y: 2 } });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test("the legend is one row inside the canvas naming only the kinds drawn; zoom steps and Fit zooms out to the lowest zoom", () => {
  const view = render(
    <ContextGraphCanvas
      edges={[
        { id: "0", source: "a", target: "b", label: "blocks" },
        { id: "1", source: "a", target: "c", label: "related" },
        { id: "2", source: "a", target: "d", label: "attached" },
      ]}
      selected={null}
      positions={{}}
      onPositions={vi.fn()}
      viewport={{ x: 0, y: 0, zoom: 0.6 }}
      onViewport={vi.fn()}
      onSelect={vi.fn()}
      onError={vi.fn()}
      nodes={[{ id: "a", label: "A" }]}
    />,
  );
  const canvas = view.getByLabelText("Connections canvas");
  // One row inside the canvas, top-right.
  const legend = within(canvas).getByRole("list", { name: "Legend" });
  // It lists only the kinds drawn, by the names on their lines, one sample per line style.
  expect(
    within(legend)
      .getAllByRole("listitem")
      .map((item) => item.textContent),
  ).toEqual(["blocks", "related", "attached"]);
  const zoom = within(canvas).getByRole("group", { name: "Zoom" });
  expect(zoom.textContent).toContain("60%");
  // The readout is not announced on every change.
  expect(within(zoom).queryByRole("status")).toBeNull();
  fireEvent.click(within(zoom).getByRole("button", { name: "Zoom in" }));
  // One press steps the shown 60% by the standard 1.2 factor.
  expect(instance.zoomTo).toHaveBeenLastCalledWith(
    expect.closeTo(0.72, 5),
    expect.anything(),
  );
  fireEvent.click(within(zoom).getByRole("button", { name: "Fit to view" }));
  // Fit zooms out to fit, but never past the controls' lowest zoom.
  expect(instance.fitView).toHaveBeenCalledWith(
    expect.objectContaining({ minZoom: 0.5, maxZoom: 1 }),
  );
});

test("the canvas stays hidden until the first fit, so the map is never seen at the starting zoom", () => {
  vi.stubGlobal(
    "Worker",
    class {
      postMessage = vi.fn();
      terminate = vi.fn();
    },
  );
  const view = render(
    <ContextGraphCanvas
      edges={[]}
      selected={null}
      positions={{}}
      onPositions={vi.fn()}
      viewport={{ x: 0, y: 0, zoom: 1 }}
      onViewport={vi.fn()}
      onSelect={vi.fn()}
      onError={vi.fn()}
      fit
      nodes={[{ id: "a", label: "A" }]}
    />,
  );
  // Pending is an opacity fade, not visibility: React Flow shows measured cards
  // with `visibility: visible`, which would leak them through a hidden canvas.
  const canvas = view.getByLabelText("Connections canvas");
  expect(canvas.hasAttribute("data-pending")).toBe(true);
  expect(canvas.style.visibility).toBe("");
});

test("a resize refits after Fit, even when the viewport syncs back, but not after a person's own pan", () => {
  vi.useFakeTimers();
  let notify: () => void = () => {};
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        notify = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  try {
    render(
      <ContextGraphCanvas
        edges={[]}
        selected={null}
        positions={{}}
        onPositions={vi.fn()}
        viewport={{ x: 0, y: 0, zoom: 1 }}
        onViewport={vi.fn()}
        onSelect={vi.fn()}
        onError={vi.fn()}
        nodes={[{ id: "a", label: "A" }]}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Fit to view" }));
    // The controlled viewport syncing back starts a move with a marker object.
    flow.onMoveStart?.({ sync: true } as unknown as MouseEvent, flow.viewport!);
    flow.onMoveStart?.(null, flow.viewport!);
    instance.fitView.mockClear();
    notify();
    act(() => vi.advanceTimersByTime(200));
    expect(instance.fitView).toHaveBeenCalledTimes(1);

    // A real wheel or pointer move is the person's: later resizes keep their view.
    flow.onMoveStart?.(new WheelEvent("wheel"), flow.viewport!);
    instance.fitView.mockClear();
    notify();
    act(() => vi.advanceTimersByTime(200));
    expect(instance.fitView).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test("Fit on a graph taller than the view lands on its top, not its middle", () => {
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  instance.getNodes = () => [{ id: "a", measured: { width: 224 } }];
  instance.getNodesBounds.mockReturnValue({
    x: 0,
    y: 0,
    width: 700,
    height: 2000,
  });
  try {
    render(
      <ContextGraphCanvas
        edges={[]}
        selected={null}
        positions={{}}
        onPositions={vi.fn()}
        viewport={{ x: 0, y: 0, zoom: 1 }}
        onViewport={vi.fn()}
        onSelect={vi.fn()}
        onError={vi.fn()}
        nodes={[{ id: "a", label: "A" }]}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Fit to view" }));
    // Fit's top padding is 52px: the first card or island header sits there.
    expect(instance.setViewport).toHaveBeenLastCalledWith(
      expect.objectContaining({ y: 52, zoom: 1 }),
      expect.anything(),
    );
  } finally {
    instance.getNodes = () => [];
    vi.restoreAllMocks();
  }
});
