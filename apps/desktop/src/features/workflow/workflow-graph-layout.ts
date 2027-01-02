import { outcomeLinks, type WorkflowRoutes } from "./workflow-routes";
import type { Step } from "./steps";

export const STEP_WIDTH = 236;
export const STEP_HEIGHT = 64;
const SIDE_WIDTH = 168;
const LANE_GAP = 26;
/** How far the first side lane runs from the step cards. */
const LANE_ROOM = 150;
/** The gap between the step cards and the card a question or a duplicate goes to. */
const LEFT_GAP = 158;
const RIGHT_GAP = 170;
const GAP = 48;
/** Where the lines that come from one side enter the card they end on. */
const PAUSE_ENTRY = [14, -14, 0];
export const MIN_GRAPH_ZOOM = 0.75;

/** Put each side arc in the first lane that is free for the length of its path. */
function laneFor(
  lanes: Array<Array<[number, number]>>,
  from: number,
  to: number,
) {
  const low = Math.min(from, to);
  const high = Math.max(from, to);
  let index = lanes.findIndex((intervals) =>
    intervals.every(([start, end]) => high < start || end < low),
  );
  if (index < 0) index = lanes.length;
  (lanes[index] ??= []).push([low, high]);
  return index;
}

export function workflowGraphLayout(
  steps: readonly Step[],
  routes: WorkflowRoutes,
) {
  const byId = new Map(steps.map(({ key }, index) => [key, index]));
  const back: Array<Array<[number, number]>> = [];
  const forward: Array<Array<[number, number]>> = [];
  const links = steps.map((step) => outcomeLinks(step, routes));
  const questions = links.flatMap((row, index) =>
    row.some(({ route }) => route?.way === "pause") ? [index] : [],
  );
  const pauseRow = questions.length
    ? Math.floor((questions[0]! + questions.at(-1)!) / 2)
    : -1;
  const duplicateRow = links.findIndex((row) =>
    row.some(({ route }) => route?.to.kind === "Duplicate"),
  );
  const rows = links.map((links, from) => {
    let straight = false;
    const onSide = { left: 0, right: 0 };
    return links.map((link) => {
      const to = link.route ? byId.get(link.route.to.id) : undefined;
      if (!straight && to === from + 1) {
        straight = true;
        return { ...link, to, side: "center" as const, lane: 0, labelRow: 0 };
      }
      const side =
        link.route?.way === "back" || link.route?.to.kind === "Duplicate"
          ? "left"
          : "right";
      const special =
        link.route?.way === "pause"
          ? pauseRow
          : link.route?.to.kind === "Duplicate"
            ? duplicateRow
            : from;
      // The way from the Duplicate card's own row is straight: it takes no lane.
      const lane =
        link.route?.to.kind === "Duplicate" &&
        from === duplicateRow &&
        onSide.left === 0
          ? 0
          : laneFor(side === "left" ? back : forward, from, to ?? special);
      return { ...link, to, side, lane, labelRow: onSide[side]++ };
    });
  });
  const lanesEnd = (lanes: number) =>
    lanes ? LANE_ROOM + LANE_GAP * (lanes - 1) : 0;
  const leftRoom = Math.max(
    lanesEnd(back.length),
    duplicateRow >= 0 ? LEFT_GAP + SIDE_WIDTH : 0,
  );
  // A line that skips ahead runs between the steps and the question card.
  const skips = rows
    .flat()
    .filter(
      ({ side, route }) => side === "right" && route && route.way !== "pause",
    );
  const pauseGap = Math.max(
    RIGHT_GAP,
    ...skips.map(({ lane }) => lanesEnd(lane + 1) + LANE_GAP),
  );
  const rightRoom = Math.max(
    lanesEnd(forward.length),
    pauseRow >= 0 ? pauseGap + SIDE_WIDTH : 0,
  );
  const left = leftRoom;
  const width = left + STEP_WIDTH + rightRoom;
  let nextTop = 0;
  const tops = rows.map((row) => {
    const top = nextTop;
    const lastLabel = Math.max(0, ...row.map(({ labelRow }) => labelRow));
    nextTop += STEP_HEIGHT + GAP + Math.max(0, lastLabel * 40 - 38);
    return top;
  });
  const height = Math.max(STEP_HEIGHT, nextTop - GAP);
  const stepTop = (index: number) => tops[index] ?? 0;
  const terminal = (index: number, side: "left" | "right") => ({
    x:
      side === "left"
        ? left - LEFT_GAP - SIDE_WIDTH
        : left + STEP_WIDTH + pauseGap,
    y: stepTop(index) + 4,
  });
  const duplicate = duplicateRow < 0 ? null : terminal(duplicateRow, "left");
  const pause = pauseRow < 0 ? null : terminal(pauseRow, "right");
  const center = left + STEP_WIDTH / 2;
  const outcomes = rows.flatMap((row, from) =>
    row.map(({ side, lane, to, labelRow, ...link }) => {
      if (side === "center") {
        const end = stepTop(to!);
        const start = stepTop(from) + STEP_HEIGHT;
        return {
          ...link,
          from,
          side,
          line: `M ${center} ${start} V ${end}`,
          x: center + 16,
          y: (end + start) / 2,
        };
      }
      const right = side === "right";
      const edge = right ? left + STEP_WIDTH : left;
      const dir = right ? 1 : -1;
      const fromY = stepTop(from) + 32;
      const y = fromY + labelRow * 40;
      const rise = y === fromY ? "" : ` H ${edge + dir * 8} V ${y}`;
      const bend = edge + dir * (LANE_ROOM + LANE_GAP * lane);
      const special =
        link.route?.way === "pause"
          ? pause
          : link.route?.to.kind === "Duplicate"
            ? duplicate
            : null;
      const endX = special ? special.x + (right ? 0 : SIDE_WIDTH) : edge;
      const endY = special
        ? special.y + 28
        : to === undefined
          ? y
          : stepTop(to) + 32 + ([8, -8, 0][lane % 3] ?? 0);
      const entry = pause
        ? pause.x + SIDE_WIDTH / 2 + (PAUSE_ENTRY[lane % 3] ?? 0)
        : 0;
      const straightToDuplicate =
        special !== null && special === duplicate && y === special.y + 28;
      const line =
        link.route?.way === "pause" && pause
          ? y < endY
            ? `M ${edge} ${fromY}${rise} H ${entry} V ${pause.y}`
            : `M ${edge} ${fromY}${rise} H ${pause.x + SIDE_WIDTH / 2} V ${pause.y + 56}`
          : link.route
            ? straightToDuplicate
              ? `M ${edge} ${fromY} H ${endX}`
              : `M ${edge} ${fromY}${rise} H ${bend} V ${endY} H ${endX}`
            : undefined;
      return {
        ...link,
        from,
        side,
        line: line && rounded(line),
        x: edge + dir * ((special ? (right ? 158 : LEFT_GAP) : LANE_ROOM) / 2),
        y,
      };
    }),
  );
  return { width, height, left, center, stepTop, outcomes, duplicate, pause };
}

const CORNER = 10;

/** The same path of straight runs (`M x y`, `H x`, `V y`) with its corners rounded. */
function rounded(path: string) {
  const points: [number, number][] = [];
  for (const [, command, first, second] of path.matchAll(
    /([MHV]) (-?[\d.]+)(?: (-?[\d.]+))?/g,
  )) {
    const [x, y] = points.at(-1) ?? [0, 0];
    points.push(
      command === "M"
        ? [Number(first), Number(second)]
        : command === "H"
          ? [Number(first), y]
          : [x, Number(first)],
    );
  }
  return points
    .map(([x, y], index) => {
      const before = points[index - 1];
      const after = points[index + 1];
      if (!before) return `M ${x} ${y}`;
      if (!after) return `L ${x} ${y}`;
      const to = ([a, b]: [number, number]) => {
        const length = Math.hypot(a - x, b - y);
        const share = length ? Math.min(CORNER, length / 2) / length : 0;
        return `${x + (a - x) * share} ${y + (b - y) * share}`;
      };
      return `L ${to(before)} Q ${x} ${y} ${to(after)}`;
    })
    .join(" ");
}
