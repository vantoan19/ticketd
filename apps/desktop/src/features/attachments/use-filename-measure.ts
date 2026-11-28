import { useLayoutEffect, useState, type RefObject } from "react";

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
    const update = () => setWidth(element.clientWidth);
    update();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, [host]);
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    let active = true;
    const apply = () => {
      if (active)
        setMeasure(() =>
          measureIn(
            useChildFont ? (element.firstElementChild ?? element) : element,
          ),
        );
    };
    apply();
    // Geist may arrive after the first measure.
    void document.fonts?.ready.then(apply);
    return () => {
      active = false;
    };
  }, [host, useChildFont]);
  return { width, measure };
}
