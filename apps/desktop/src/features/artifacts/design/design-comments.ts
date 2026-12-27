/** Where a comment sits on a Design, in parts of its screen. */
import type { PlaceMark } from "../preview-discussion";
import type { HtmlPreviewElement } from "@/features/attachments/html-preview-bridge";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { FileLocator } from "@/lib/api/discussions";
import type { Destination } from "./design-model";

export type DesignPlace = Extract<FileLocator, { kind: "design" }>;

const SCALE = 10_000;

const parts = (value: number, of: number) =>
  Math.round(Math.min(1, Math.max(0, value / of)) * SCALE);

/** The destination a place is on, as the outline and canvas name it. */
export const placeDestination = (place: DesignPlace) =>
  place.state ?? place.screen;

/** The element under a point: a control first, else the smallest one there. */
export function elementAt(
  elements: HtmlPreviewElement[],
  x: number,
  y: number,
) {
  const there = elements.filter(
    (each) =>
      x >= each.x &&
      x <= each.x + each.width &&
      y >= each.y &&
      y <= each.y + each.height,
  );
  there.sort(
    (a, b) =>
      Number(b.control) - Number(a.control) ||
      a.width * a.height - b.width * b.height,
  );
  return there[0] ?? null;
}

/** The place of an element or region on a destination, with its running context. */
export function designPlace(
  design: ArtifactDesign,
  destination: Destination,
  flow: string | null,
  target:
    | { element: HtmlPreviewElement; x: number; y: number }
    | {
        element: null;
        x: number;
        y: number;
        width?: number;
        height?: number;
      },
): DesignPlace {
  const { width, height } = destination.screen;
  const step =
    design.flows
      .find((each) => each.id === flow)
      ?.steps.indexOf(destination.id) ?? -1;
  return {
    kind: "design",
    screen: destination.screen.id,
    state: destination.kind === "state" ? destination.id : null,
    flow: step < 0 ? null : flow,
    step: step < 0 ? null : step + 1,
    title: destination.title,
    selector: target.element?.selector ?? null,
    words: target.element?.words ?? "",
    control: target.element?.control ?? false,
    x: parts(target.x, width),
    y: parts(target.y, height),
    width: "width" in target ? parts(target.width ?? 0, width) : 0,
    height: "height" in target ? parts(target.height ?? 0, height) : 0,
  };
}

/** How many open comments are on one screen or state. */
export const commentsOn = (
  pins: PlaceMark[] | undefined,
  destination: string,
) =>
  (pins ?? []).reduce(
    (sum, { locator, count }) =>
      locator.kind === "design" && placeDestination(locator) === destination
        ? sum + count
        : sum,
    0,
  );
