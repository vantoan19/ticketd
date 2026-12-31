/**
 * Where a box stands beside its part. It is worked out when the canvas rests and
 * set in canvas units, so a move costs nothing and the box follows the canvas.
 */
import {
  useEffect,
  useLayoutEffect,
  useState,
  useSyncExternalStore,
} from "react";
import type { PlacedScreen } from "../canvas/arrange";
import type { Box } from "./part";

/** What each canvas showed when it last rested. */
const rested = new WeakMap<Element, string>();

/** The canvas as it last came to rest: changes once per move, never during it. */
export function useRestView(canvas: Element | null) {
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
      if (!element) return "";
      if (!element.hasAttribute("data-moving"))
        rested.set(
          element,
          `${element.dataset.zoom ?? ""} ${element.style.backgroundPosition} ${element.clientWidth} ${element.clientHeight}`,
        );
      return rested.get(element) ?? "";
    },
  );
}

/** v9's distances on the glass, between the part, the box and the canvas edges. */
const BESIDE = 40;
const LEFT = 16;
const EDGE = 12;
const NAMED = 36;
const UNDER = 14;

type Seat = { x: number; y: number };

export function seatOnGlass(
  part: Box,
  box: { width: number; height: number },
  canvas: { width: number; height: number; foot: number },
  named: boolean,
): Seat {
  const low = canvas.foot ? canvas.foot + 24 : EDGE;
  const right = Math.min(
    part.x + part.width + BESIDE,
    canvas.width - box.width - EDGE,
  );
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
 * Puts the box held by `element` beside `part` (in the screen's own pixels), in
 * canvas units. Where nothing is laid out, it stands right of the part.
 */
export function useSeat(
  element: HTMLElement | null,
  screen: PlacedScreen,
  part: Box,
  named: boolean,
) {
  const canvas = element?.closest(".design-canvas") ?? null;
  const view = useRestView(canvas);
  // Words and answers change how tall the box is.
  const [height, setHeight] = useState(0);
  useEffect(() => {
    if (!element) return;
    const sized = new ResizeObserver(() => setHeight(element.offsetHeight));
    sized.observe(element);
    return () => sized.disconnect();
  }, [element]);
  useLayoutEffect(() => {
    // In the sheet of a small window the box stands where the sheet is.
    if (!element || element.closest(".design-sheet")) return;
    const put = (x: number, y: number) => {
      element.style.setProperty("left", `${x}px`);
      element.style.setProperty("top", `${y}px`);
    };
    const drawn = [
      ...(canvas?.querySelectorAll<HTMLElement>("[data-screen]") ?? []),
    ]
      .find((each) => each.dataset.screen === screen.id)
      ?.querySelector(".design-screen-page")
      ?.getBoundingClientRect();
    if (!canvas || !drawn?.width)
      return put(
        screen.x + part.x + part.width + BESIDE,
        screen.y + part.y - 6,
      );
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
        foot:
          canvas.querySelector<HTMLElement>(".design-foot")?.offsetHeight ?? 0,
      },
      named,
    );
    put(screen.x + (glass.x - at.x) / zoom, screen.y + (glass.y - at.y) / zoom);
    // `height` is the box's, `view` where the canvas rests.
  }, [
    element,
    canvas,
    screen,
    part.x,
    part.y,
    part.width,
    part.height,
    named,
    height,
    view,
  ]);
}
