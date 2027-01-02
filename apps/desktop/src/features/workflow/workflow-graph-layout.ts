import { outcomeLinks, type WorkflowRoutes } from "./workflow-routes";
import type { Step } from "./steps";

export const STEP_WIDTH = 236;
export const STEP_HEIGHT = 64;
const SIDE_WIDTH = 168;
const LANE_GAP = 28;
const LABEL_ROOM = 164;
const GAP = 48;
const PAD = 24;
export const MIN_GRAPH_ZOOM = 0.75;

/** Put each side arc in the first lane that is free for the length of its path. */
export function laneFor(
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
      const lane = laneFor(
        side === "left" ? back : forward,
        from,
        to ?? special,
      );
      return { ...link, to, side, lane, labelRow: onSide[side]++ };
    });
  });
  const room = (lanes: number, terminal: boolean) =>
    lanes ? LABEL_ROOM + LANE_GAP * lanes + (terminal ? SIDE_WIDTH : 0) : 0;
  const left = PAD + room(back.length, duplicateRow >= 0);
  const width = left + STEP_WIDTH + PAD + room(forward.length, pauseRow >= 0);
  let nextTop = PAD;
  const tops = rows.map((row) => {
    const top = nextTop;
    const lastLabel = Math.max(0, ...row.map(({ labelRow }) => labelRow));
    nextTop += STEP_HEIGHT + GAP + Math.max(0, lastLabel * 40 - 38);
    return top;
  });
  const height = Math.max(STEP_HEIGHT + PAD * 2, nextTop - GAP + PAD + 16);
  const stepTop = (index: number) => tops[index] ?? PAD;
  const terminal = (index: number, side: "left" | "right") => ({
    x: side === "left" ? PAD : width - PAD - SIDE_WIDTH,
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
          line: `M ${center} ${start} V ${end}`,
          x: center + 18,
          y: (end + start) / 2,
        };
      }
      const right = side === "right";
      const edge = right ? left + STEP_WIDTH : left;
      const dir = right ? 1 : -1;
      const fromY = stepTop(from) + 32;
      const y = fromY + labelRow * 40;
      const rise = y === fromY ? "" : ` H ${edge + dir * 8} V ${y}`;
      const bend = edge + dir * (LABEL_ROOM + LANE_GAP * lane);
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
          : stepTop(to) + 32 + ((lane % 3) - 1) * 7;
      const line =
        link.route?.way === "pause" && pause
          ? `M ${edge} ${fromY}${rise} H ${pause.x + Math.min(SIDE_WIDTH - 12, 28 + lane * LANE_GAP)} V ${y < endY ? pause.y : pause.y + 56}`
          : link.route
            ? `M ${edge} ${fromY}${rise} H ${bend} V ${endY} H ${endX}`
            : undefined;
      return {
        ...link,
        from,
        line,
        x: right ? edge + 12 : edge - LABEL_ROOM + 10,
        y,
      };
    }),
  );
  return { width, height, left, center, stepTop, outcomes, duplicate, pause };
}
