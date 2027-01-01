/**
 * The arrows of one page, in one layer between the screens. They are drawn again
 * only for a new arrangement, another screen pointed at, and a zoom come to rest.
 */
import { memo, useEffect, useMemo, useState } from "react";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { PlacedScreen } from "./arrange";
import { farFrom, routes, type Arrow } from "./arrows";
import "./arrows.css";

function Line({ arrow, kind }: { arrow: Arrow; kind: "near" | "far" }) {
  return (
    <g data-arrow={arrow.id} data-kind={kind}>
      <path d={arrow.d} />
      <path
        className="design-arrow-tip"
        d="M-6 -4.5L0 0L-6 4.5"
        style={{
          transform: `translate(${arrow.x}px, ${arrow.y}px) scale(var(--k)) rotate(${arrow.turn}deg)`,
        }}
      />
    </g>
  );
}

const Lines = memo(function Lines({ arrows }: { arrows: Arrow[] }) {
  return arrows.map((arrow) => (
    <Line key={arrow.id} arrow={arrow} kind="near" />
  ));
});

/** The screen under the pointer, else the one the keys are on. */
function usePointedAt(layer: Element | null) {
  const [hovered, setHovered] = useState<string | null>(null);
  const [focused, setFocused] = useState<string | null>(null);
  useEffect(() => {
    const canvas = layer?.closest<HTMLElement>(".design-canvas");
    if (!canvas) return;
    const screenOf = (target: EventTarget | null) =>
      (target as Element | null)
        ?.closest?.("[data-screen]")
        ?.getAttribute("data-screen") ?? null;
    const move = (event: PointerEvent) => {
      // A drag moves the canvas, which draws nothing.
      if (!event.buttons) setHovered(screenOf(event.target));
    };
    const leave = () => setHovered(null);
    const focus = (event: FocusEvent) => setFocused(screenOf(event.target));
    const blur = (event: FocusEvent) =>
      setFocused(screenOf(event.relatedTarget));
    canvas.addEventListener("pointermove", move);
    canvas.addEventListener("pointerleave", leave);
    canvas.addEventListener("focusin", focus);
    canvas.addEventListener("focusout", blur);
    return () => {
      canvas.removeEventListener("pointermove", move);
      canvas.removeEventListener("pointerleave", leave);
      canvas.removeEventListener("focusin", focus);
      canvas.removeEventListener("focusout", blur);
    };
  }, [layer]);
  return hovered ?? focused;
}

export function ArrowLayer({
  flows,
  screens,
  zoom,
}: {
  flows: ArtifactDesign["flows"];
  screens: PlacedScreen[];
  /** The zoom at rest. */
  zoom: number;
}) {
  const [layer, setLayer] = useState<SVGSVGElement | null>(null);
  const found = useMemo(() => routes(flows, screens), [flows, screens]);
  const on = usePointedAt(layer);
  return (
    <svg ref={setLayer} className="design-arrows" aria-hidden="true">
      <Lines arrows={found.near} />
      {on &&
        farFrom(found, on, zoom).map((arrow) => (
          <Line key={arrow.id} arrow={arrow} kind="far" />
        ))}
    </svg>
  );
}
