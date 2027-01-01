/**
 * The outline of the part an open box is about, inside its screen. On a control, a
 * picture or a card its edges can be pulled to say what size you wish.
 */
import type { PointerEvent } from "react";
import { EDGES, pulled, type Box, type Edge, type Size } from "./part";

const rect = ({ x, y, width, height }: Box) => ({
  left: x,
  top: y,
  width,
  height,
});

export function PartOutline({
  part,
  wish,
  screen,
  area,
  name,
  side,
  onWish,
  onPulling,
}: {
  part: Box;
  wish: Size | null;
  screen: Size;
  /** An area has no colors of its own, so it is filled. */
  area?: boolean;
  /** The part's name, said on the outline while you write about it. */
  name?: string | undefined;
  side?: "under" | "above" | "in";
  /** Absent where the size cannot be asked for. */
  onWish?: ((size: Size) => void) | undefined;
  /** An edge is being pulled: only the part and its size are there. */
  onPulling?: (pulling: boolean) => void;
}) {
  if (part.width <= 0 || part.height <= 0) return null;
  const shown: Box = wish ? { ...part, ...wish } : part;
  const pull = (edge: Edge) => (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0 || !onWish) return;
    event.preventDefault();
    event.stopPropagation();
    const handle = event.currentTarget;
    // The canvas scales the screen, so its drawn width says how much.
    const page = handle.closest(".design-screen-page");
    const scale = page
      ? page.getBoundingClientRect().width / screen.width || 1
      : 1;
    const from = { x: event.clientX, y: event.clientY };
    onPulling?.(true);
    const move = (to: globalThis.PointerEvent) => {
      const next = pulled(
        shown,
        edge,
        (to.clientX - from.x) / scale,
        (to.clientY - from.y) / scale,
        screen,
      );
      onWish({ width: next.width, height: next.height });
    };
    const end = () => {
      onPulling?.(false);
      // A pull that ends beside the screen is not a click on the canvas.
      const swallow = (click: Event) => click.stopPropagation();
      window.addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => window.removeEventListener("click", swallow, true));
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  };
  const handles =
    onWish &&
    EDGES.map((edge) => (
      <span
        key={edge}
        className="design-handle"
        data-edge={edge}
        data-float=""
        data-box-part=""
        aria-hidden="true"
        onPointerDown={pull(edge)}
      />
    ));
  return (
    <>
      <div
        className="design-outline"
        data-kind={area ? "area" : undefined}
        style={rect(part)}
      >
        {name && !wish && <b data-side={side}>{name}</b>}
        {!wish && handles}
      </div>
      {wish && (
        <div className="design-outline" data-kind="wish" style={rect(shown)}>
          <b data-side="under">
            {wish.width} × {wish.height}
          </b>
          {handles}
        </div>
      )}
    </>
  );
}
