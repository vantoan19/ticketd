/**
 * The Workflow graph of design version 9: the same cards and lanes as the
 * graph in Settings, with the ways out drawn closer and with round corners.
 */
import {
  laneFor,
  STEP_HEIGHT,
  STEP_WIDTH,
  type workflowGraphLayout,
} from "./workflow-graph-layout";
import { outcomeLinks, type WorkflowRoutes } from "./workflow-routes";
import type { Step } from "./steps";

const SIDE_WIDTH = 168;
const PITCH = 112;
/** From a card's side to the first lane, and between lanes. */
const FIRST_LANE = 150;
const LANE = 26;
/** From a card's side to where Needs info and Duplicate stand. */
const PAUSE_GAP = 170;
const DUPLICATE_GAP = 158;
/** Where an outcome's name sits beside its card. */
const LABEL_AT = 79;
const RADIUS = 10;
const PAUSE_OFFSETS = [14, -14, 0];

type Point = [number, number];

/** A path through the points, turning each corner in a quarter circle. */
function rounded(points: Point[]) {
  const toward = (from: Point, to: Point): Point => {
    const length = Math.hypot(to[0] - from[0], to[1] - from[1]) || 1;
    const by = Math.min(RADIUS, length / 2) / length;
    return [from[0] + (to[0] - from[0]) * by, from[1] + (to[1] - from[1]) * by];
  };
  let path = `M ${points[0]!.join(" ")}`;
  for (let at = 1; at < points.length - 1; at += 1) {
    const corner = points[at]!;
    const before = toward(corner, points[at - 1]!);
    const after = toward(corner, points[at + 1]!);
    path += ` L ${before.join(" ")} Q ${corner.join(" ")} ${after.join(" ")}`;
  }
  return `${path} L ${points.at(-1)!.join(" ")}`;
}

export function drawnGraphLayout(
  steps: readonly Step[],
  routes: WorkflowRoutes,
): ReturnType<typeof workflowGraphLayout> {
  const byId = new Map(steps.map(({ key }, index) => [key, index]));
  const back: Array<Array<[number, number]>> = [];
  const forward: Array<Array<[number, number]>> = [];
  const links = steps.map((step) => outcomeLinks(step, routes));
  const asking = links.flatMap((row, index) =>
    row.some(({ route }) => route?.way === "pause") ? [index] : [],
  );
  const pauseRow = asking.length
    ? Math.floor((asking[0]! + asking.at(-1)!) / 2)
    : -1;
  const duplicateRow = links.findIndex((row) =>
    row.some(({ route }) => route?.to.kind === "Duplicate"),
  );
  const rows = links.map((row, from) => {
    let straight = false;
    const onSide = { left: 0, right: 0 };
    return row.map((link) => {
      const to = link.route ? byId.get(link.route.to.id) : undefined;
      if (!straight && to === from + 1) {
        straight = true;
        return { ...link, to, side: "center" as const, lane: 0, labelRow: 0 };
      }
      const pause = link.route?.way === "pause";
      const duplicate = link.route?.to.kind === "Duplicate";
      const side: "left" | "right" =
        link.route?.way === "back" || duplicate ? "left" : "right";
      // A way to Duplicate is a straight line; it takes no lane.
      const lane = duplicate
        ? 0
        : laneFor(
            side === "left" ? back : forward,
            from,
            to ?? (pause ? pauseRow : from),
          );
      return { ...link, to, side, lane, labelRow: onSide[side]++ };
    });
  });
  const lanes = (count: number) =>
    count ? FIRST_LANE + LANE * (count - 1) : 0;
  const pauseRoom = pauseRow < 0 ? 0 : PAUSE_GAP + SIDE_WIDTH;
  const left = Math.max(
    duplicateRow < 0 ? 0 : DUPLICATE_GAP + SIDE_WIDTH,
    lanes(back.length),
  );
  const right = Math.max(
    pauseRoom,
    // The pause lanes end on Needs info and need no room of their own.
    pauseRow < 0 ? lanes(forward.length) : 0,
  );
  const width = left + STEP_WIDTH + right;
  let nextTop = 0;
  const tops = rows.map((row) => {
    const top = nextTop;
    const last = Math.max(0, ...row.map(({ labelRow }) => labelRow));
    nextTop += PITCH + Math.max(0, last * 40 - 38);
    return top;
  });
  const height = Math.max(STEP_HEIGHT, nextTop - (PITCH - STEP_HEIGHT));
  const stepTop = (index: number) => tops[index] ?? 0;
  const middle = (index: number) => stepTop(index) + STEP_HEIGHT / 2;
  const duplicate =
    duplicateRow < 0
      ? null
      : {
          x: left - DUPLICATE_GAP - SIDE_WIDTH,
          y: stepTop(duplicateRow) + 4,
        };
  const pause =
    pauseRow < 0
      ? null
      : { x: left + STEP_WIDTH + PAUSE_GAP, y: stepTop(pauseRow) + 4 };
  const center = left + STEP_WIDTH / 2;
  const outcomes = rows.flatMap((row, from) =>
    row.map(({ side, lane, to, labelRow, ...link }) => {
      if (side === "center") {
        const start = stepTop(from) + STEP_HEIGHT;
        const end = stepTop(to!);
        return {
          ...link,
          from,
          line: `M ${center} ${start} V ${end}`,
          x: center + 16,
          y: (start + end) / 2,
        };
      }
      const dir = side === "right" ? 1 : -1;
      const edge = side === "right" ? left + STEP_WIDTH : left;
      const fromY = middle(from);
      const y = fromY + labelRow * 40;
      const start: Point[] = [[edge, fromY]];
      if (y !== fromY) start.push([edge + dir * 8, fromY], [edge + dir * 8, y]);
      let line: string | undefined;
      if (link.route?.way === "pause" && pause) {
        const across = pause.x + SIDE_WIDTH / 2 + PAUSE_OFFSETS[lane % 3]!;
        line = rounded([
          ...start,
          [across, y],
          [across, y < pause.y + 28 ? pause.y : pause.y + 56],
        ]);
      } else if (link.route?.to.kind === "Duplicate" && duplicate) {
        line = rounded([...start, [duplicate.x + SIDE_WIDTH, y]]);
      } else if (link.route) {
        const bend = edge + dir * (FIRST_LANE + LANE * lane);
        const end =
          to === undefined ? y : middle(to) + (lane % 2 === 0 ? 8 : -8);
        line = rounded([...start, [bend, y], [bend, end], [edge, end]]);
      }
      return {
        ...link,
        from,
        line,
        x: edge + dir * LABEL_AT,
        y,
      };
    }),
  );
  return { width, height, left, center, stepTop, outcomes, duplicate, pause };
}
