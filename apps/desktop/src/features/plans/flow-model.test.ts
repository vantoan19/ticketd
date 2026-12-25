import { expect, test } from "vitest";
import {
  buildFlowMap,
  flowBranch,
  flowColumns,
  flowLine,
  flowWhy,
  layoutFlow,
  type FlowBox,
} from "./flow-model";

type Lanes = [string[], string[], string[]];

function map(
  lanes: Lanes,
  edges: [string, string][],
  status: Record<string, string> = {},
) {
  return buildFlowMap(
    lanes.flat().map((reference) => ({
      reference,
      title: `${reference} title`,
      status: (status[reference] ?? "Todo") as "Todo",
      availability: null,
    })),
    {
      lanes,
      edges: edges.map(([blocker, dependent]) => ({ blocker, dependent })),
      undrawn: 0,
      tickets: {},
    },
  );
}

const references = (items: { reference: string }[]) =>
  items.map((item) => item.reference);

test("tickets that unlock others come first, chain by chain", () => {
  const columns = flowColumns(
    map(
      [["T-A9", "T-A1", "T-A5", "T-A2"], ["T-B1", "T-B2", "T-B5"], ["T-C2"]],
      [
        ["T-A1", "T-B1"],
        ["T-A2", "T-B2"],
        ["T-B2", "T-C2"],
        ["T-A5", "T-B5"],
        // T-A1 and T-A5 are one chain.
        ["T-A5", "T-B1"],
      ],
      { "T-A2": "In progress" },
    ),
  );

  expect(columns.columns.map(references)).toEqual([
    ["T-A2", "T-A5", "T-A1", "T-A9"],
    ["T-B2", "T-B5", "T-B1"],
    ["T-C2"],
  ]);
});

test("a card spans the rows of the cards placed beside it", () => {
  const { spans, rows } = flowColumns(
    map(
      [["T-A1", "T-A2"], ["T-B1", "T-B2"], []],
      [
        ["T-A1", "T-B1"],
        ["T-A1", "T-B2"],
      ],
    ),
  );

  expect(spans.get("T-A1")).toEqual({ from: 0, to: 1 });
  expect(spans.get("T-A2")).toEqual({ from: 2, to: 2 });
  expect(rows).toBe(3);
});

test("a branch keeps every ticket linked to its origin and no other", () => {
  const whole = map(
    [["T-A1", "T-A2"], ["T-B1"], ["T-C1"]],
    [
      ["T-A1", "T-B1"],
      ["T-B1", "T-C1"],
    ],
  );
  const { ordered } = flowColumns(
    whole,
    flowBranch(whole.byReference.get("T-C1")!),
  );

  expect(references(ordered)).toEqual(["T-A1", "T-B1", "T-C1"]);
});

test("a card sits in the middle of its rows, or follows the scroll when they are taller than the pane", () => {
  const cards = [
    { reference: "parent", from: 0, to: 2, height: 80 },
    { reference: "one", from: 0, to: 0, height: 80 },
    { reference: "two", from: 1, to: 1, height: 100 },
    { reference: "three", from: 2, to: 2, height: 80 },
  ];

  const roomy = layoutFlow(cards, 3, 600);
  expect(roomy.height).toBe(280);
  expect(roomy.slots.get("parent")).toMatchObject({
    top: 100,
    follows: false,
  });

  expect(layoutFlow(cards, 3, 200).slots.get("parent")).toMatchObject({
    top: 0,
    max: 200,
    follows: true,
  });
});

const box = (column: number, y: number): FlowBox => ({
  column,
  x: column * 400,
  y,
  width: 300,
  height: 80,
});
const line = (from: FlowBox, to: FlowBox, cards: FlowBox[] = []) =>
  flowLine({ from, to, head: 58, rowTops: [0, 90, 180], cards });

test("a line to the next column runs straight, or turns in the gap between", () => {
  expect(line(box(0, 0), box(1, 0)).path).toBe("M300 98H398");
  expect(line(box(0, 0), box(1, 90)).path).toBe(
    "M300 98H339Q349 98 349 108V178Q349 188 359 188H398",
  );
});

test("a line that skips a column crosses it through a free row", () => {
  const middle = box(1, 0);
  const drawn = line(box(0, 0), box(2, 0), [box(0, 0), middle, box(2, 0)]);

  // Over the card in the way, along the row above it.
  expect(drawn.path).toContain("Q780 56");
  expect(drawn.path.endsWith("L798 98")).toBe(true);
});

test("a line inside a column runs along the left of its cards", () => {
  const drawn = line(box(2, 0), box(2, 90));

  expect(drawn.tail).toEqual([800, 120]);
  expect(drawn.path).toContain("L791 ");
  expect(drawn.path.endsWith("L798 188")).toBe(true);
});

test("a card says what it waits for, or what it unlocks", () => {
  const whole = map(
    [["T-A1", "T-A2"], ["T-B1", "T-B2"], []],
    [
      ["T-A1", "T-B1"],
      ["T-A1", "T-B2"],
    ],
  );
  const why = (reference: string) => flowWhy(whole.byReference.get(reference)!);

  expect(why("T-A1")).toBe("Unlocks 2 tickets");
  expect(flowWhy({ ...whole.byReference.get("T-A2")!, group: "Ready" })).toBe(
    "Can start now",
  );
  const blocker = {
    reference: "T-X1",
    title: "Outside",
    status: "Todo" as const,
    inside_plan: false,
    trashed: false,
    unresolved: true,
  };
  const waiting = { ...whole.byReference.get("T-B1")!, waitsOn: [blocker] };
  expect(flowWhy(waiting)).toBe("Needs T-X1 outside Plan");
  expect(
    flowWhy({
      ...waiting,
      waitsOn: [blocker, { ...blocker, reference: "T-X2" }],
    }),
  ).toBe("Needs T-X1 +1");
});

test("a Todo ticket its source holds is not Ready and cannot start", () => {
  // Neither Ready nor Blocked.
  const item = map([["T-A1"], [], []], []).byReference.get("T-A1")!;

  expect(item.group).toBe("Held by source");
  expect(flowWhy(item)).toBe("No open blockers");
});
