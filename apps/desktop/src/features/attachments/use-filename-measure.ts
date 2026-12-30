import { useLayoutEffect, useState, type RefObject } from "react";
import {
  isContentVisibilityHidden,
  observeMeasuredLine,
} from "@/lib/line-resize-observer";

const FONT_CACHE_LIMIT = 4096;

type MeasureContext =
  CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

let sharedContext: MeasureContext | null | undefined;
let sharedFont = "";
const fontMeasurers = new Map<string, (text: string) => number>();

function getMeasureContext(ownerDocument: Document): MeasureContext | null {
  if (sharedContext !== undefined) return sharedContext;
  let context: MeasureContext | null =
    typeof OffscreenCanvas === "undefined"
      ? null
      : new OffscreenCanvas(1, 1).getContext("2d");
  if (!context && typeof CanvasRenderingContext2D !== "undefined") {
    // Some desktop WebViews only expose a 2D context on an HTML canvas.
    const canvas = ownerDocument.createElement("canvas");
    canvas.width = canvas.height = 1;
    context = canvas.getContext("2d");
  }
  sharedContext = context;
  return context;
}

/** Measures text in the font the element draws with; null where there is no canvas (a test). */
function measureIn(element: Element): ((text: string) => number) | null {
  const context = getMeasureContext(element.ownerDocument);
  if (!context) return null;
  // The `font` shorthand reads empty in some engines, so it is assembled.
  const style = getComputedStyle(element);
  const font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  let cached = fontMeasurers.get(font);
  if (!cached) {
    const widths = new Map<string, number>();
    cached = (text: string) => {
      const hit = widths.get(text);
      if (hit !== undefined) return hit;
      if (sharedFont !== font) {
        context.font = font;
        sharedFont = font;
      }
      const measuredWidth = context.measureText(text).width;
      if (widths.size >= FONT_CACHE_LIMIT) widths.clear();
      widths.set(text, measuredWidth);
      return measuredWidth;
    };
    fontMeasurers.set(font, cached);
  }
  return cached;
}

type Measurement = {
  width: number;
  measure: ((text: string) => number) | null;
};

const INITIAL_MEASUREMENT: Measurement = { width: 0, measure: null };

export function useFilenameMeasure(
  host: RefObject<HTMLElement | null>,
  useChildFont = true,
) {
  const [measurement, setMeasurement] =
    useState<Measurement>(INITIAL_MEASUREMENT);
  useLayoutEffect(() => {
    const element = host.current;
    if (!element) return;
    let active = true;
    let measured = false;
    const readMeasure = () =>
      measureIn(
        useChildFont ? (element.firstElementChild ?? element) : element,
      );
    const apply = () => {
      if (!active || !measured) return;
      const nextMeasure = readMeasure();
      setMeasurement((prev) =>
        prev.measure === nextMeasure ? prev : { ...prev, measure: nextMeasure },
      );
    };
    const update = () => {
      const nextWidth = element.clientWidth;
      // Hidden with its page, a name keeps its fit for the next visit.
      if (measured && !nextWidth) return;
      if (measured) {
        setMeasurement((prev) =>
          prev.width === nextWidth ? prev : { ...prev, width: nextWidth },
        );
        return;
      }
      measured = true;
      const nextMeasure = readMeasure();
      setMeasurement((prev) =>
        prev.width === nextWidth && prev.measure === nextMeasure
          ? prev
          : { width: nextWidth, measure: nextMeasure },
      );
    };
    // A skipped row is measured when it comes near the view.
    if (!isContentVisibilityHidden(element)) update();
    // Geist may arrive after the first measure.
    if (document.fonts?.status !== "loaded")
      void document.fonts?.ready.then(() => {
        fontMeasurers.clear();
        sharedFont = "";
        apply();
      });
    const release =
      typeof ResizeObserver === "undefined"
        ? undefined
        : observeMeasuredLine(element, update);
    return () => {
      active = false;
      release?.();
    };
  }, [host, useChildFont]);
  return measurement;
}
