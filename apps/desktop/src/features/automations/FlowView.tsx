import { useEffect, useEffectEvent } from "react";
import { useReactFlow, useStore } from "@xyflow/react";
import { ZoomControls } from "@/components/ui/graph-kit";
import {
  automaticViewport,
  focusZoom,
  READABLE_ZOOM,
  VIEW_MARGIN as MARGIN,
  ZOOM_ROOM,
} from "@/features/automations/canvas-layout";

/** As small as a run's flow is shrunk to be seen whole. */
const LEAST_READ_ZOOM = 0.62;

/** Around a flow that fits with room to spare. */
const PADDING = 0.2;

/**
 * Keeps a flow in view and readable, for the editor and a run alike. The whole
 * flow is fitted when a step is added or removed (`shape`) and when the canvas
 * changes size, as when a panel opens beside it. A flow too wide or tall to
 * read whole is not shrunk to fit: it stays at a readable size, showing the
 * `selected` card with the start of its failure path (shrunk to half at most,
 * so the two show together), or else the `start` cards (the top of the flow
 * when there are none), and the rest is a scroll away. No card is left cut in
 * half at an edge: the view moves, or shrinks a little more, until none is. The Fit button shows
 * the whole flow, as small as that takes. Whatever takes focus on the canvas
 * is brought into view.
 */
export function FlowView({
  shape,
  selected,
  start,
  followSelection = false,
}: {
  shape: string;
  selected: string | null;
  /** What to show first while nothing is selected, as the steps a run reached. */
  start?: string[];
  /** Reveals a card selected from outside the canvas, such as a timeline. */
  followSelection?: boolean;
}) {
  const flow = useReactFlow();
  const width = useStore((state) => state.width);
  const height = useStore((state) => state.height);
  const zoom = useStore((state) => state.transform[2]);
  const minZoom = useStore((state) => state.minZoom);
  const maxZoom = useStore((state) => state.maxZoom);
  const canvas = useStore((state) => state.domNode);
  /** Fits the whole flow when it reads whole; says whether it did. */
  const fitReadable = () => {
    const bounds = flow.getNodesBounds(flow.getNodes());
    // A run's flow is shown at full size, or a little smaller, centred.
    if (followSelection && bounds.width && bounds.height) {
      const fitted = Math.min(
        1,
        (width - 24) / bounds.width,
        (height - 20) / bounds.height,
      );
      if (fitted < LEAST_READ_ZOOM) return false;
      void flow.setViewport({
        zoom: fitted,
        x: (width - fitted * bounds.width) / 2 - bounds.x * fitted,
        y: (height - fitted * bounds.height) / 2 - bounds.y * fitted,
      });
      return true;
    }
    const room = (side: number) => (side - 2 * MARGIN) / READABLE_ZOOM;
    if (bounds.width > room(width) || bounds.height > room(height))
      return false;
    void flow.fitView({ minZoom: READABLE_ZOOM, maxZoom: 1, padding: PADDING });
    return true;
  };
  const fit = () => {
    if (fitReadable()) return;
    const nodes = flow.getNodes();
    const bounds = flow.getNodesBounds(nodes);
    // A failure path leaves its step's side: show where it goes as well.
    const failure = flow
      .getEdges()
      .find(
        (edge) => edge.source === selected && edge.sourceHandle === "failure",
      );
    const ids = selected
      ? [selected, ...(failure ? [failure.target] : [])]
      : (start ?? []);
    const shown = nodes.filter((node) => ids.includes(node.id));
    const first = nodes[0];
    const focus = shown.length > 0 ? shown : first ? [first] : [];
    if (focus.length === 0) return;
    const focusBox = flow.getNodesBounds(focus);
    const cards = nodes
      .filter((node) => node.type === "card")
      .map((node) => flow.getNodesBounds([node]));
    void flow.setViewport(
      automaticViewport(
        bounds,
        focusBox,
        { width, height },
        selected === null,
        // Shrunk, within limits, so the failure path shows beside its card.
        failure ? focusZoom(focusBox, { width, height }) : READABLE_ZOOM,
        cards,
        // The selected card (or the first shown) stays whole, whatever else does not fit.
        flow.getNodesBounds(focus.slice(0, 1)),
      ),
    );
  };
  /**
   * Fit, when asked for: the whole flow, every card, label and +, in the room
   * beside the panel, as small as that takes (down to the canvas's least).
   */
  const fitWhole = () =>
    fitReadable() ||
    void flow.fitView({
      minZoom,
      maxZoom: 1,
      padding: {
        top: `${MARGIN}px`,
        left: `${MARGIN}px`,
        right: `${MARGIN}px`,
        bottom: `${ZOOM_ROOM}px`,
      },
    });
  // Zoomed out, a run's labels grow against their cards.
  useEffect(() => {
    if (followSelection)
      canvas?.style.setProperty(
        "--flow-label-scale",
        String(Math.min(1.55, Math.max(1, 1 / zoom))),
      );
  }, [canvas, followSelection, zoom]);
  // The card selected when the canvas resizes; choosing another card alone
  // leaves the view where the person put it.
  const refit = useEffectEvent(fit);
  useEffect(() => refit(), [shape, width, height]);
  useEffect(() => {
    if (followSelection && selected) refit();
  }, [followSelection, selected]);
  // The canvas is moved by a transform, not scrolled, so the browser does not
  // bring a focused card or + into view by itself.
  useEffect(() => {
    if (!canvas) return;
    const reveal = (event: FocusEvent) => {
      const target = event.target;
      if (!(target instanceof Element) || !target.closest(".react-flow__node"))
        return;
      // The browser has already scrolled the canvas's clipped boxes to show
      // it, which the transform does not know of: undo that, then pan.
      for (
        let box: Element | null = target.parentElement;
        box && canvas.contains(box);
        box = box.parentElement
      ) {
        box.scrollLeft = 0;
        box.scrollTop = 0;
      }
      const box = canvas.getBoundingClientRect();
      const item = target.getBoundingClientRect();
      const by = (low: number, high: number, from: number, to: number) =>
        from < low ? low - from : to > high ? high - to : 0;
      const dx = by(
        box.left + MARGIN,
        box.right - MARGIN,
        item.left,
        item.right,
      );
      const dy = by(
        box.top + MARGIN,
        box.bottom - ZOOM_ROOM,
        item.top,
        item.bottom,
      );
      if (dx === 0 && dy === 0) return;
      const view = flow.getViewport();
      void flow.setViewport({ ...view, x: view.x + dx, y: view.y + dy });
    };
    canvas.addEventListener("focusin", reveal);
    return () => canvas.removeEventListener("focusin", reveal);
  }, [canvas, flow]);
  return (
    <div className="flow-zoom">
      <ZoomControls
        zoom={zoom}
        min={minZoom}
        max={maxZoom}
        onZoomOut={() => void flow.zoomOut()}
        onZoomIn={() => void flow.zoomIn()}
        onReset={() => void flow.zoomTo(1)}
        onFit={fitWhole}
      />
    </div>
  );
}
