/** Where a waiting or new comment sits on a screen, and the size wished for it. */
import type { FileLocator } from "@/lib/api/discussions";
import type { Destination } from "../design-model";
import type { DesignPlace } from "../design-comments";

const SCALE = 10_000;

export type Box = { x: number; y: number; width: number; height: number };
export type Size = { width: number; height: number };

/** The part, in the screen's own pixels. */
export function boxOf(place: DesignPlace, { screen }: Destination): Box {
  return {
    x: (place.x / SCALE) * screen.width,
    y: (place.y / SCALE) * screen.height,
    width: (place.width / SCALE) * screen.width,
    height: (place.height / SCALE) * screen.height,
  };
}

export const isDesignPlace = (locator: FileLocator): locator is DesignPlace =>
  locator.kind === "design";

/** The smallest box around both. */
export function union(a: Box, b: Box): Box {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return {
    x,
    y,
    width: Math.max(a.x + a.width, b.x + b.width) - x,
    height: Math.max(a.y + a.height, b.y + b.height) - y,
  };
}

/** A card or a box, as the page's script names it. */
const BOX_NAME = /( card|^Box)$/;

/** Controls, pictures and boxes can be asked to have another size; plain text cannot. */
export const resizable = (place: DesignPlace) =>
  place.width > 0 &&
  (place.control || place.words === "Picture" || BOX_NAME.test(place.words));

/** One key for everything said about one part. */
export const partKey = (place: DesignPlace) =>
  [
    place.state ?? place.screen,
    place.selector ?? [place.x, place.y, place.width, place.height].join(),
  ].join(" ");

const WISH = /\s*Make it this size: \d+ × \d+\.$/;

/** The words with the sentence that says the wished size, for a reader without it. */
export const sayingSize = (words: string, size: Size) =>
  `${words.replace(WISH, "")} Make it this size: ${size.width} × ${size.height}.`.trim();

/** An edge or corner of the outline, as compass letters. */
export const EDGES = ["n", "e", "s", "w", "ne", "nw", "se", "sw"] as const;
export type Edge = (typeof EDGES)[number];

const SNAP = 8;
const MARGIN = 24;
const LEAST: Size = { width: 24, height: 16 };

const clamp = (value: number, low: number, high: number) =>
  Math.min(high, Math.max(low, value));
/** Whole even pixels, or the screen's own margin when close to it. */
const snap = (value: number, end: number) =>
  Math.abs(value - end) < SNAP ? end : Math.round(value / 2) * 2;

/** The outline after one of its edges moved by `dx`, `dy` in screen pixels. */
export function pulled(
  from: Box,
  edge: Edge,
  dx: number,
  dy: number,
  screen: Size,
): Box {
  let left = from.x;
  let top = from.y;
  let right = from.x + from.width;
  let bottom = from.y + from.height;
  if (edge.includes("e"))
    right = clamp(
      snap(right + dx, screen.width - MARGIN),
      left + LEAST.width,
      screen.width,
    );
  if (edge.includes("w"))
    left = clamp(snap(left + dx, MARGIN), 0, right - LEAST.width);
  if (edge.includes("s"))
    bottom = clamp(
      snap(bottom + dy, screen.height - 28),
      top + LEAST.height,
      screen.height,
    );
  if (edge.includes("n"))
    top = clamp(snap(top + dy, 20), 0, bottom - LEAST.height);
  return {
    x: Math.round(left),
    y: Math.round(top),
    width: Math.round(right - left),
    height: Math.round(bottom - top),
  };
}

export const sendingWords = (sending: { unconfirmed: boolean }) =>
  sending.unconfirmed
    ? "Not certain that it arrived. Answer in the Chat."
    : "On its way";

/** The room a part's name takes under or above its outline, in screen pixels. */
const LABEL = { width: 90, height: 18, below: 7, above: 25 };

const overlap = (a: Box, b: Box) =>
  Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x)) *
  Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));

const holds = (outer: Box, inner: Box) =>
  outer.x <= inner.x &&
  outer.y <= inner.y &&
  outer.x + outer.width >= inner.x + inner.width &&
  outer.y + outer.height >= inner.y + inner.height;

/**
 * Where a part's name goes: under its outline, else above it, whichever covers
 * less of the other parts. The whole screen is named inside itself.
 */
export function nameSide(
  part: Box,
  parts: Box[],
  screen: Size,
): "under" | "above" | "in" {
  if (part.width >= screen.width && part.height >= screen.height) return "in";
  const others = parts.filter((each) => !holds(each, part));
  const covered = (y: number) =>
    others.reduce(
      (sum, each) =>
        sum +
        overlap(
          { x: part.x, y, width: LABEL.width, height: LABEL.height },
          each,
        ),
      0,
    );
  const under = part.y + part.height + LABEL.below;
  if (under + LABEL.height > screen.height) return "above";
  return covered(under) <= covered(part.y - LABEL.above) ? "under" : "above";
}
