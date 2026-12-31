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

const isWhole = (
  target: { x: number; y: number; width?: number; height?: number },
  { screen }: Destination,
) =>
  !target.x &&
  !target.y &&
  (target.width ?? 0) >= screen.width &&
  (target.height ?? 0) >= screen.height;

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
    // The person's name for the part, which the Agent and every list show.
    words: target.element
      ? (target.element.name ?? target.element.words)
      : "width" in target
        ? isWhole(target, destination)
          ? "Whole screen"
          : "Area"
        : "",
    control: target.element?.control ?? false,
    // A part is remembered by its own box; an area by what was drawn.
    x: parts(target.element?.x ?? target.x, width),
    y: parts(target.element?.y ?? target.y, height),
    width: parts(
      target.element?.width ?? ("width" in target ? (target.width ?? 0) : 0),
      width,
    ),
    height: parts(
      target.element?.height ?? ("height" in target ? (target.height ?? 0) : 0),
      height,
    ),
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
