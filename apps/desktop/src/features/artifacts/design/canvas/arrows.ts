/**
 * Where each screen of one page leads, as the flows say. Neighbors in a row get
 * a short line in the gap between them; the others are drawn for one screen at a
 * time, the one pointed at.
 */
import type { PlacedScreen } from "./arrange";

export type Arrow = {
  /** `from>to`. */
  id: string;
  d: string;
  /** Where the tip stands, and how it is turned. */
  x: number;
  y: number;
  turn: number;
};

export type Routes = {
  near: Arrow[];
  /** By the screen they start at, in the order the flows name them. */
  far: Map<string, string[]>;
  screens: Map<string, PlacedScreen>;
};

/** Neighbors stand about this far apart, and within this height of each other. */
const GAP = 80;
const SLACK = 60;
const ROW = 100;
/** The corner of a long arrow, and how far apart several of them run. */
const BEND = 28;
const LANE = 26;
const LANES = 6;

export function routes(
  flows: readonly { steps: readonly string[] }[],
  placed: readonly PlacedScreen[],
): Routes {
  const screens = new Map(placed.map((each) => [each.id, each]));
  const near: Arrow[] = [];
  const far = new Map<string, string[]>();
  const seen = new Set<string>();
  for (const { steps } of flows)
    for (let step = 1; step < steps.length; step++) {
      const from = screens.get(steps[step - 1]!);
      const to = screens.get(steps[step]!);
      if (!from || !to || from === to) continue;
      const id = `${from.id}>${to.id}`;
      if (seen.has(id)) continue;
      seen.add(id);
      if (
        Math.abs(from.y - to.y) < ROW &&
        Math.abs(to.x - from.x - from.width - GAP) < SLACK
      ) {
        const y = from.y + Math.min(from.height, to.height) / 2;
        near.push({
          id,
          d: `M${from.x + from.width + 14} ${y}H${to.x - 16}`,
          x: to.x - 14,
          y,
          turn: 0,
        });
      } else far.set(from.id, [...(far.get(from.id) ?? []), to.id]);
    }
  return { near, far, screens };
}

/** The long arrows of one screen. `zoom` keeps their tips clear of the page. */
export function farFrom(found: Routes, id: string, zoom: number): Arrow[] {
  const from = found.screens.get(id);
  if (!from) return [];
  return (found.far.get(id) ?? []).map((target, index) => {
    const to = found.screens.get(target)!;
    const lane = index % LANES;
    const down = to.y > from.y + ROW;
    const up = to.y < from.y - ROW;
    const side = to.x > from.x ? BEND : -BEND;
    const x1 = from.x + from.width / 2 + (lane - 0.5) * 60;
    const x2 = to.x + to.width * 0.76;
    const mid =
      (up ? to.y + to.height : from.y + from.height) + 44 + lane * LANE;
    const y1 = up ? from.y - ROW : from.y + from.height + 14;
    const y2 = down ? to.y - 8 / zoom : to.y + to.height + 16;
    return {
      id: `${id}>${target}`,
      d:
        `M${x1} ${y1}V${mid + (up ? BEND : -BEND)}` +
        `Q${x1} ${mid} ${x1 + side} ${mid}H${x2 - side}` +
        `Q${x2} ${mid} ${x2} ${mid + (down ? BEND : -BEND)}V${y2}`,
      x: x2,
      y: y2,
      turn: down ? 90 : -90,
    };
  });
}
