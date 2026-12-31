/**
 * The outline of the part an open box is about, inside its screen. On a control or a
 * picture its edges can be pulled to say what size you wish.
 */
import type { PointerEvent } from "react";
import { EDGES, pulled, type Box, type Edge, type Size } from "./part";

export function PartOutline({
  part,
  wish,
  screen,
  onWish,
}: {
  part: Box;
  wish: Size | null;
  screen: Size;
  /** Absent where the size cannot be asked for. */
  onWish?: ((size: Size) => void) | undefined;
}) {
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
  return (
    <div
      className="design-outline"
      style={{
        left: shown.x,
        top: shown.y,
        width: shown.width,
        height: shown.height,
      }}
    >
      {wish && (
        <b data-keep-size="">
          {wish.width} × {wish.height}
        </b>
      )}
      {onWish &&
        EDGES.map((edge) => (
          <span
            key={edge}
            className="design-handle"
            data-edge={edge}
            data-float=""
            data-box-part=""
            data-keep-size=""
            aria-hidden="true"
            onPointerDown={pull(edge)}
          />
        ))}
    </div>
  );
}
