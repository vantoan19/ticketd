import { expect, test } from "vitest";
import { CARD_HEIGHT, CARD_WIDTH, layoutContextGraph } from "./context-layout";
import { segmentHitsRect } from "./edge-routing";

test("leaves every line room for its label and arrowhead between the cards", () => {
  const edges = [
    { source: "t3", target: "t1", label: "blocks" },
    { source: "t2", target: "t1", label: "mentions" },
    { source: "spec", target: "t1", label: "mentions" },
    { source: "spec", target: "t3", label: "mentions" },
  ];
  const points = layoutContextGraph({
    nodes: ["t1", "t2", "t3", "spec"],
    edges,
    positions: {},
    center: "t1",
  });
  for (const edge of edges) {
    const a = points[edge.source]!;
    const b = points[edge.target]!;
    // Free stretch of the line outside both cards, measured along it.
    const d = Math.hypot(b.x - a.x, b.y - a.y);
    const ux = Math.abs(b.x - a.x) / d;
    const uy = Math.abs(b.y - a.y) / d;
    const reach = Math.min(
      ux ? CARD_WIDTH / 2 / ux : Infinity,
      uy ? CARD_HEIGHT / 2 / uy : Infinity,
    );
    const label = edge.label.length * 6.8 + 16;
    expect(d - 2 * reach, `${edge.source}->${edge.target}`).toBeGreaterThan(
      label * ux + 18 * uy + 14,
    );
  }
});

test("lays out cycles deterministically and preserves existing positions", () => {
  const input = {
    nodes: ["a", "b", "c"],
    edges: [
      { source: "a", target: "b" },
      { source: "b", target: "c" },
      { source: "c", target: "a" },
    ],
    positions: { a: { x: 12, y: 34 } },
  };
  const first = layoutContextGraph(input);
  expect(first.a).toEqual({ x: 12, y: 34 });
  expect(first).toEqual(layoutContextGraph(input));
  expect(Number.isFinite(first.c?.x)).toBe(true);
  expect(first.b).not.toEqual(first.c);
});

test("a card squeezed between placed cards settles above them with room for its label", () => {
  const positions = { a: { x: 400, y: 240 }, b: { x: 400, y: 384 } };
  const points = layoutContextGraph({
    nodes: ["c", "b", "a"],
    positions,
    edges: [{ source: "a", target: "c", label: "blocks" }],
  });
  expect(points).toMatchObject(positions);
  expect(points.c!.x).toBeCloseTo(400);
  expect(points.c!.y).toBeCloseTo(123);
});

test("cards moving only vertically finish separating in their original column", () => {
  const points = layoutContextGraph({
    nodes: ["a", "b", "c", "d"],
    positions: { a: { x: 500, y: 330 } },
    edges: [],
  });
  expect(points.d!.x).toBe(points.b!.x);
  expect(points.d!.y).toBeGreaterThan(points.b!.y + CARD_HEIGHT);
  expect(points.d!.y).toBeLessThan(points.a!.y - CARD_HEIGHT);
});

test("swapping cards keeps both dependency lines clear of the center card", () => {
  const points = layoutContextGraph({
    nodes: ["a", "b", "c", "d"],
    center: "a",
    edges: [
      { source: "a", target: "b", label: "blocks" },
      { source: "a", target: "c", label: "blocks" },
      { source: "b", target: "c", label: "blocks" },
      { source: "b", target: "d", label: "blocks" },
    ],
    positions: {},
  });
  const center = {
    x: points.a!.x - CARD_WIDTH / 2,
    y: points.a!.y - CARD_HEIGHT / 2,
    width: CARD_WIDTH,
    height: CARD_HEIGHT,
  };
  expect(segmentHitsRect(points.b!, points.c!, center)).toBe(false);
  expect(segmentHitsRect(points.b!, points.d!, center)).toBe(false);
});

function overlaps(points: Record<string, { x: number; y: number }>) {
  const ids = Object.keys(points);
  const pairs: string[] = [];
  for (let i = 0; i < ids.length; i++)
    for (let j = i + 1; j < ids.length; j++) {
      const a = points[ids[i]!]!;
      const b = points[ids[j]!]!;
      if (Math.abs(a.x - b.x) < CARD_WIDTH && Math.abs(a.y - b.y) < CARD_HEIGHT)
        pairs.push(`${ids[i]}/${ids[j]}`);
    }
  return pairs;
}

test.each([14, 49])("no two cards overlap with %i neighbours", (count) => {
  const nodes = ["hub", ...Array.from({ length: count }, (_, i) => `n${i}`)];
  const points = layoutContextGraph({
    nodes,
    center: "hub",
    edges: nodes.slice(1).map((target) => ({ source: "hub", target })),
    positions: {},
  });
  expect(overlaps(points)).toEqual([]);
  expect(
    layoutContextGraph({ nodes, center: "hub", edges: [], positions: {} }).hub,
  ).toEqual(points.hub);
});

test("cards added to a placed map never cover existing cards", () => {
  const existing = layoutContextGraph({
    nodes: ["c", "a", "b", "d"],
    edges: [],
    positions: {},
    center: "c",
  });
  const added = ["n1", "n2", "n3", "n4", "n5", "n6"];
  const points = layoutContextGraph({
    nodes: ["c", "a", "b", "d", ...added],
    edges: added.map((id) => ({ source: "c", target: id })),
    positions: existing,
    center: "c",
  });
  const ids = Object.keys(points);
  for (let i = 0; i < ids.length; i++)
    for (let j = i + 1; j < ids.length; j++) {
      const a = points[ids[i]!]!;
      const b = points[ids[j]!]!;
      expect(
        Math.abs(a.x - b.x) < CARD_WIDTH && Math.abs(a.y - b.y) < CARD_HEIGHT,
        `${ids[i]}/${ids[j]}`,
      ).toBe(false);
    }
});
