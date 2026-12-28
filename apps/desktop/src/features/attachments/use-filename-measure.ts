import { useLayoutEffect, useState, type RefObject } from "react";
import {
  isContentVisibilityHidden,
  observeMeasuredLine,
} from "@/lib/line-resize-observer";

/** Measures text in the font the element draws with; null where there is no canvas (a test). */
function measureIn(element: Element): ((text: string) => number) | null {
  let context:
    CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D | null =
    typeof OffscreenCanvas === "undefined"
      ? null
      : new OffscreenCanvas(1, 1).getContext("2d");
  if (!context && typeof CanvasRenderingContext2D !== "undefined") {
    // Some desktop WebViews only expose a 2D context on an HTML canvas.
    const canvas = element.ownerDocument.createElement("canvas");
    canvas.width = canvas.height = 1;
    context = canvas.getContext("2d");
  }
  if (!context) return null;
  // The `font` shorthand reads empty in some engines, so it is assembled.
  const style = getComputedStyle(element);
  context.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  return (text) => context.measureText(text).width;
}

export function useFilenameMeasure(
  host: RefObject<HTMLElement | null>,
  useChildFont = true,
) {
  const [width, setWidth] = useState(0);
  const [measure, setMeasure] = useState<((text: string) => number) | null>(
    null,
  );
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    let active = true;
    let measured = false;
    const apply = () => {
      if (active && measured)
        setMeasure(() =>
          measureIn(
            useChildFont ? (element.firstElementChild ?? element) : element,
          ),
        );
    };
    const update = () => {
      // Hidden with its page, a name keeps its fit for the next visit.
      if (measured && !element.clientWidth) return;
      setWidth(element.clientWidth);
      if (measured) return;
      measured = true;
      apply();
    };
    // A skipped row is measured when it comes near the view.
    if (!isContentVisibilityHidden(element)) update();
    // Geist may arrive after the first measure.
    if (document.fonts?.status !== "loaded")
      void document.fonts?.ready.then(apply);
    const release =
      typeof ResizeObserver === "undefined"
        ? undefined
        : observeMeasuredLine(element, update);
    return () => {
      active = false;
      release?.();
    };
  }, [host, useChildFont]);
  return { width, measure };
}
