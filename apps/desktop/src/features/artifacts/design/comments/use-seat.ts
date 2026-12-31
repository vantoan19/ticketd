/**
 * Where a box stands beside its part. It is worked out when the canvas rests and
 * set in canvas units, so a move costs nothing and the box follows the canvas.
 */
import { useEffect, useLayoutEffect, useState, useSyncExternalStore } from "react";
import type { PlacedScreen } from "../canvas/arrange";
import type { Box } from "./part";

/** The canvas as it last came to rest: changes once per move, never during it. */
export function useRestView(canvas: Element | null) {
  const [last] = useState(() => ({ view: "" }));
  return useSyncExternalStore(
    (changed) => {
      if (!canvas) return () => {};
      const observer = new MutationObserver(() => {
        if (!canvas.hasAttribute("data-moving")) changed();
      });
      observer.observe(canvas, {
        attributeFilter: ["data-moving", "data-zoom", "style"],
      });
      const resized = new ResizeObserver(changed);
      resized.observe(canvas);
      return () => {
        observer.disconnect();
        resized.disconnect();
      };
    },
    () => {
      const element = canvas as HTMLElement | null;
      if (element && !element.hasAttribute("data-moving"))
        last.view = `${element.dataset.zoom ?? ""} ${element.style.backgroundPosition} ${element.clientWidth} ${element.clientHeight}`;
      return last.view;
    },
  );
}

/** v9's distances on the glass, between the part, the box and the canvas edges. */
const BESIDE = 40;
const LEFT = 16;
const EDGE = 12;
const NAMED = 36;
const UNDER = 14;

export type Seat = { x: number; y: number };

export function seatOnGlass(
  part: Box,
  box: { width: number; height: number },
  canvas: { width: number; height: number; foot: number },
  named: boolean,
): Seat {
  const low = canvas.foot ? canvas.foot + 24 : EDGE;
  const right = Math.min(part.x + part.width + BESIDE, canvas.width - box.width - EDGE);
  const left = Math.max(part.x - box.width - LEFT, EDGE);
  // How much of the part each side would cover.
  const hidesRight = part.x + part.width + BESIDE - right;
  const hidesLeft = left + box.width + LEFT - part.x;
  let x = hidesRight <= 0 || hidesRight < hidesLeft ? right : left;
  let y = part.y - 6;
  if (Math.min(hidesRight, hidesLeft) > 4) {
    x = part.x;
    y = part.y + part.height + (named ? NAMED : UNDER);
    if (y + box.height > canvas.height - low) y = part.y - box.height - BESIDE;
  }
  const clamp = (value: number, low: number, high: number) =>
    Math.min(Math.max(low, high), Math.max(low, value));
  return {
    x: clamp(x, EDGE, canvas.width - box.width - EDGE),
    y: clamp(y, EDGE, canvas.height - box.height - low),
  };
}

/**
 * The place, in canvas units, of the box held by `element` beside `part` (in the
 * screen's own pixels). Where nothing is laid out, it stands right of the part.
 */
export function useSeat(
  element: HTMLElement | null,
  screen: PlacedScreen,
  part: Box,
  named: boolean,
  held: unknown,
): Seat {
  const [canvas, setCanvas] = useState<Element | null>(null);
  const view = useRestView(canvas);
  const [seat, setSeat] = useState<Seat | null>(null);
  useEffect(() => {
    setCanvas(element?.closest(".design-canvas") ?? null);
  }, [element]);
  useLayoutEffect(() => {
    if (!element || !canvas) return;
    const page = canvas.querySelector(
      `[data-screen="${CSS.escape(screen.id)}"] .design-screen-page`,
    );
    const drawn = page?.getBoundingClientRect();
    if (!drawn?.width) return;
    const frame = canvas.getBoundingClientRect();
    const zoom = drawn.width / screen.width;
    const at = { x: drawn.left - frame.left, y: drawn.top - frame.top };
    const glass = seatOnGlass(
      {
        x: at.x + part.x * zoom,
        y: at.y + part.y * zoom,
        width: part.width * zoom,
        height: part.height * zoom,
      },
      { width: element.offsetWidth, height: element.offsetHeight },
      {
        width: canvas.clientWidth,
        height: canvas.clientHeight,
        foot: canvas.querySelector<HTMLElement>(".design-foot")?.offsetHeight ?? 0,
      },
      named,
    );
    const next = {
      x: screen.x + (glass.x - at.x) / zoom,
      y: screen.y + (glass.y - at.y) / zoom,
    };
    setSeat((old) => (old?.x === next.x && old.y === next.y ? old : next));
    // `held` is what changes the box's height, `view` where the canvas rests.
  }, [element, canvas, screen, part.x, part.y, part.width, part.height, named, held, view]);
  return (
    seat ?? { x: screen.x + part.x + part.width + BESIDE, y: screen.y + part.y - 6 }
  );
}
