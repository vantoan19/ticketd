/** Image regions in parts of 10,000 of the picture's width and height. */
import type { FileLocator } from "@/lib/api/discussions";

export type Region = Extract<FileLocator, { kind: "image_region" }>;

const SCALE = 10_000;
/** One arrow press: 2% of the picture. */
const STEP = 200;

const clamp = (value: number, max: number) => Math.min(Math.max(value, 0), max);

/** The rectangle between two points given as fractions of the picture. */
export function regionBetween(
  a: { x: number; y: number },
  b: { x: number; y: number },
): Region {
  const part = (value: number) => clamp(Math.round(value * SCALE), SCALE);
  const x = Math.min(part(a.x), part(b.x));
  const y = Math.min(part(a.y), part(b.y));
  return {
    kind: "image_region",
    x,
    y,
    width: Math.max(part(a.x), part(b.x)) - x,
    height: Math.max(part(a.y), part(b.y)) - y,
  };
}

/** Arrows move the region; with Shift they resize it. Null for any other key. */
export function moveRegion(
  region: Region,
  key: string,
  resize: boolean,
): Region | null {
  const steps: Record<string, [number, number]> = {
    ArrowLeft: [-STEP, 0],
    ArrowRight: [STEP, 0],
    ArrowUp: [0, -STEP],
    ArrowDown: [0, STEP],
  };
  const step = steps[key];
  if (!step) return null;
  const [dx, dy] = step;
  return resize
    ? {
        ...region,
        width: clamp(region.width + dx, SCALE - region.x),
        height: clamp(region.height + dy, SCALE - region.y),
      }
    : {
        ...region,
        x: clamp(region.x + dx, SCALE - region.width),
        y: clamp(region.y + dy, SCALE - region.height),
      };
}

export function regionStyle(region: Region) {
  const percent = (value: number) => `${value / (SCALE / 100)}%`;
  return {
    left: percent(region.x),
    top: percent(region.y),
    width: percent(region.width),
    height: percent(region.height),
  };
}
