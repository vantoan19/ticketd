// Flow's layout as pure functions. A Plan's Flow is three columns, Now, Next and
// Later, with a line for every link between two cards. Tickets that unlock
// others come first, chain by chain; each card sits in the rows of the chain
// hanging from it.
import type { PlanFlowSnapshot } from "@/lib/api/plans";

type FlowWork = NonNullable<PlanFlowSnapshot["work"]>;
export type FlowBlocker = FlowWork["tickets"][string]["waits_on"][number];

export type FlowGroup = "In progress" | "In review" | "Ready" | "Blocked";

export type FlowItem = {
  reference: string;
  title: string;
  status: string;
  /** The word on the card: the status, or for a Todo ticket its readiness. */
  group: string;
  /** 0 Now, 1 Next, 2 Later. */
  column: number;
  /** Linked tickets of this Plan: the ones it needs, and the ones it unlocks. */
  up: FlowItem[];
  down: FlowItem[];
  /** The cards placed beside this one, in the rows it spans. */
  children: FlowItem[];
  waitsOn: FlowBlocker[];
  cycle: boolean;
};

export type FlowMap = {
  items: FlowItem[];
  byReference: Map<string, FlowItem>;
  roots: FlowItem[];
};

const groupOrder = (group: string) =>
  ["In progress", "In review", "Ready", "Blocked"].indexOf(group) + 1 || 5;

/** Tickets that share a chain stay together, so their lines stay short. */
function clusterRoots(roots: FlowItem[]) {
  const chain = new Map<FlowItem, number>();
  let chains = 0;
  for (const root of roots) {
    if (chain.has(root)) continue;
    const id = chains++;
    const queue = [root];
    chain.set(root, id);
    for (const item of queue)
      for (const linked of [...item.up, ...item.down])
        if (!chain.has(linked)) {
          chain.set(linked, id);
          queue.push(linked);
        }
  }
  // A stable sort: the order inside a chain stays.
  return roots.sort((left, right) => chain.get(left)! - chain.get(right)!);
}

export function buildFlowMap(
  members: PlanFlowSnapshot["members"],
  work: FlowWork,
): FlowMap {
  const known = new Map(members.map((member) => [member.reference, member]));
  const byReference = new Map<string, FlowItem>();
  const items: FlowItem[] = [];
  work.lanes.forEach((lane, column) => {
    for (const reference of lane) {
      const member = known.get(reference);
      if (!member) continue;
      const ticket = work.tickets[reference];
      const item: FlowItem = {
        reference,
        title: member.title,
        status: member.status,
        group:
          member.status === "Todo"
            ? // Neither Ready nor Blocked: its source holds it.
              (member.availability ?? "Held by source")
            : member.status,
        column,
        up: [],
        down: [],
        children: [],
        waitsOn: ticket?.waits_on ?? [],
        cycle: ticket?.cycle ?? false,
      };
      items.push(item);
      byReference.set(reference, item);
    }
  });
  for (const { blocker, dependent } of work.edges) {
    const from = byReference.get(blocker);
    const to = byReference.get(dependent);
    if (!from || !to) continue;
    to.up.push(from);
    from.down.push(to);
  }
  const newestFirst = (left: FlowItem, right: FlowItem) =>
    right.reference.localeCompare(left.reference);
  const roots: FlowItem[] = [];
  // Cards beside one parent keep the order of their columns.
  for (const item of items) {
    // Beside the blocker one column back when there is one, so the line is short.
    const parent =
      item.up.find((blocker) => blocker.column === item.column - 1) ??
      item.up.find((blocker) => blocker.column < item.column);
    if (parent) parent.children.push(item);
    else roots.push(item);
  }
  roots.sort(
    (left, right) =>
      Number(!left.down.length) - Number(!right.down.length) ||
      groupOrder(left.group) - groupOrder(right.group) ||
      newestFirst(left, right),
  );
  clusterRoots(roots);
  return { items, byReference, roots };
}

/** Every ticket linked to `origin`, over any number of steps, and itself. */
export function flowBranch(origin: FlowItem) {
  const branch = new Set([origin]);
  for (const item of branch)
    for (const linked of [...item.up, ...item.down]) branch.add(linked);
  return branch;
}

/** The rows one card spans, both ends counted. */
export type FlowSpan = { from: number; to: number };

export function flowColumns(map: FlowMap, only?: ReadonlySet<FlowItem>) {
  const columns: [FlowItem[], FlowItem[], FlowItem[]] = [[], [], []];
  const ordered: FlowItem[] = [];
  const spans = new Map<string, FlowSpan>();
  let row = 0;
  const place = (item: FlowItem) => {
    if (only && !only.has(item)) return;
    const from = row;
    columns[item.column]!.push(item);
    ordered.push(item);
    item.children.forEach(place);
    if (from === row) row++;
    spans.set(item.reference, { from, to: row - 1 });
  };
  map.roots.forEach(place);
  return { columns, ordered, spans, rows: row };
}

const ROW_GAP = 10;

export type FlowSlot = {
  /** The highest and lowest the card may sit within its rows. */
  min: number;
  max: number;
  top: number;
  /** Its rows are taller than the pane: the card follows the scroll. */
  follows: boolean;
};

/**
 * Where each card stands, from the heights the cards measure. A card sits in the
 * middle of its rows, or follows the scroll when they are taller than `room`.
 */
export function layoutFlow(
  cards: ReadonlyArray<{ reference: string; height: number } & FlowSpan>,
  rows: number,
  room: number,
) {
  const heights = Array<number>(rows).fill(0);
  for (const card of cards)
    if (card.from === card.to)
      heights[card.from] = Math.max(heights[card.from]!, card.height);
  for (const { from, to, height } of cards) {
    if (to === from) continue;
    const taken =
      heights
        .slice(from, to + 1)
        .reduce((sum, value) => sum + value + ROW_GAP, 0) - ROW_GAP;
    if (taken < height) heights[to]! += height - taken;
  }
  const rowTops = [0];
  for (const height of heights)
    rowTops.push(rowTops.at(-1)! + height + ROW_GAP);
  const slots = new Map<string, FlowSlot>();
  for (const { reference, from, to, height } of cards) {
    const min = rowTops[from]!;
    const max = rowTops[to + 1]! - ROW_GAP - height;
    const follows = to > from && max - min + height > room;
    slots.set(reference, {
      min,
      max,
      follows,
      top: follows ? min : Math.round((min + max) / 2),
    });
  }
  return { height: Math.max(0, rowTops.at(-1)! - ROW_GAP), rowTops, slots };
}

/** A card's rectangle in the columns: y counts from the top of its stack. */
export type FlowBox = {
  column: number;
  x: number;
  y: number;
  width: number;
  height: number;
};
type Point = [x: number, y: number];

const CORNER = 8;

function roundedPath(points: Point[]) {
  const kept = points
    .filter(
      (point, index) =>
        !index ||
        Math.abs(point[0] - points[index - 1]![0]) +
          Math.abs(point[1] - points[index - 1]![1]) >
          0.5,
    )
    // Drop the middle of three points in one straight line.
    .filter((point, index, all) => {
      const before = all[index - 1];
      const after = all[index + 1];
      if (!before || !after) return true;
      return !(
        (point[0] === before[0] && point[0] === after[0]) ||
        (point[1] === before[1] && point[1] === after[1])
      );
    });
  let d = `M${kept[0]![0]} ${kept[0]![1]}`;
  for (let index = 1; index < kept.length - 1; index++) {
    const [x1, y1] = kept[index - 1]!;
    const [x2, y2] = kept[index]!;
    const [x3, y3] = kept[index + 1]!;
    const radius = Math.min(
      CORNER,
      (Math.abs(x2 - x1) + Math.abs(y2 - y1)) / 2,
      (Math.abs(x3 - x2) + Math.abs(y3 - y2)) / 2,
    );
    d += `L${x2 - Math.sign(x2 - x1) * radius} ${y2 - Math.sign(y2 - y1) * radius}Q${x2} ${y2} ${x2 + Math.sign(x3 - x2) * radius} ${y2 + Math.sign(y3 - y2) * radius}`;
  }
  return `${d}L${kept.at(-1)!.join(" ")}`;
}

/** Pre-buckets Flow cards by column so skip-column routing scans only middle columns. */
export function bucketFlowCards(
  cards: Iterable<FlowBox>,
): [FlowBox[], FlowBox[], FlowBox[]] {
  const columns: [FlowBox[], FlowBox[], FlowBox[]] = [[], [], []];
  for (const card of cards) {
    columns[card.column]?.push(card);
  }
  return columns;
}

/**
 * The line of one link: its path, the dot it leaves from and the arrowhead.
 * `head` is the height of the column headings above the stacks. A link to the
 * next column runs through the gap between them; one that skips a column takes
 * a free row of the column between; one inside a column runs along its left.
 */
export function flowLine({
  from,
  to,
  head,
  rowTops,
  cards,
  cardsByColumn,
}: {
  from: FlowBox;
  to: FlowBox;
  head: number;
  rowTops: readonly number[];
  cards?: readonly FlowBox[];
  cardsByColumn?: readonly (readonly FlowBox[])[];
}) {
  const right = from.x + from.width;
  const left = to.x - 2;
  const end = head + to.y + to.height / 2;
  const step = to.column - from.column;
  let tail: Point = [right, head + from.y + from.height / 2];
  let path: string;
  if (step === 1) {
    const start = tail[1];
    const middle = (right + left) / 2;
    const radius = Math.min(10, Math.abs(end - start) / 2);
    const way = Math.sign(end - start);
    path = way
      ? `M${right} ${start}H${middle - radius}Q${middle} ${start} ${middle} ${start + way * radius}V${end - way * radius}Q${middle} ${end} ${middle + radius} ${end}H${left}`
      : `M${right} ${start}H${left}`;
  } else if (step > 1) {
    const start = tail[1];
    const between: readonly FlowBox[] = cardsByColumn
      ? step === 2
        ? (cardsByColumn[from.column + 1] ?? [])
        : cardsByColumn.slice(from.column + 1, to.column).flat()
      : (cards ?? []).filter(
          (card) => card.column > from.column && card.column < to.column,
        );
    const free = (y: number, above: number, below: number) =>
      !between.some(
        (card) =>
          y > head + card.y - above && y < head + card.y + card.height + below,
      );
    const distance = (y: number) => Math.abs(y - start) + Math.abs(y - end);
    // Level with one of its cards, else the free row nearest to both.
    let middle: number | undefined;
    if (free(start, 5, 5)) middle = start;
    else if (free(end, 5, 5)) middle = end;
    else {
      let bestDistance = Infinity;
      for (const rowTop of rowTops) {
        const raw = head + rowTop - 5;
        if (!free(raw, 3, 3)) continue;
        const candidate = Math.max(head - 2, raw);
        const currentDistance = distance(candidate);
        if (currentDistance < bestDistance) {
          bestDistance = currentDistance;
          middle = candidate;
        }
      }
    }
    middle ??= start;
    path = roundedPath([
      [right, start],
      [right + 14, start],
      [right + 14, middle],
      [left - 18, middle],
      [left - 18, end],
      [left, end],
    ]);
  } else {
    const start =
      head + from.y + (to.y > from.y ? from.height - 18 : /* upward */ 18);
    const gutter = from.x - 9;
    tail = [from.x, start];
    path = roundedPath([
      [from.x, start],
      [gutter, start],
      [gutter, end],
      [left, end],
    ]);
  }
  return { path, tail, head: `M${left - 4} ${end - 4}l4 4 -4 4` };
}

/** The one line a card gives for why it stands where it does. */
export function flowWhy(item: FlowItem) {
  if (item.cycle) return "Blocked by a cycle";
  const [first, ...more] = item.waitsOn;
  if (first)
    return `Needs ${first.reference}${more.length ? ` +${more.length}` : first.inside_plan ? "" : " outside Plan"}`;
  if (item.down.length)
    return `Unlocks ${item.down.length === 1 ? item.down[0]!.reference : `${item.down.length} tickets`}`;
  return item.group === "Ready" ? "Can start now" : "No open blockers";
}
