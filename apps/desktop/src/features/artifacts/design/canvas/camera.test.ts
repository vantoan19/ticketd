import { describe, expect, it } from "vitest";
import {
  between,
  fitAll,
  keepInSight,
  located,
  openView,
  PANEL_ROOM,
  visible,
  zoomTo,
} from "./camera";

/** The canvas in a window of 1440 by 900, less the sidebar and header. */
const size = { width: 1181, height: 820 };
const col = (at: number) => at * 470;
const screens = [
  ...[0, 1, 2, 3, 4, 5].map((at) => ({
    id: `top${at}`,
    x: col(at),
    y: 0,
    width: 390,
    height: 720,
  })),
  ...[0, 1, 2].map((at) => ({
    id: `low${at}`,
    x: col(at),
    y: 1000,
    width: 390,
    height: 720,
  })),
];
const titles = [{ id: "buy", title: "Buy", x: 0, y: -20 }];

describe("the camera over a Design", () => {
  it("fits everything and its titles, at 36%", () => {
    const view = fitAll(screens, titles, size);
    expect(Math.round(view.z * 100)).toBe(36);
    // Centered in the room the field leaves free.
    expect(view.x + (2740 / 2) * view.z).toBeCloseTo(590.5);
  });

  it("starts everything below a notice at the top, and leaves one screen be", () => {
    const noticed = { ...size, noticed: true };
    const topOf = (view: { y: number; z: number }) =>
      view.y + (titles[0]!.y - 120) * view.z;
    // Room for the notice's 74px and its gap, and for the title's own reach.
    expect(topOf(fitAll(screens, titles, noticed))).toBeGreaterThanOrEqual(112);
    expect(openView(screens[4]!, noticed)).toEqual(openView(screens[4]!, size));
  });

  it("opens a screen whole, at 93% here, and calls it the one you are at", () => {
    const view = openView(screens[4]!, size);
    expect(Math.round(view.z * 100)).toBe(93);
    expect(located(view, screens, size)).toBe("top4");
    expect(located(fitAll(screens, titles, size), screens, size)).toBeNull();
  });

  it.each([
    ["a desktop screen alone", [0], 0, 65, []],
    ["the first of a row", [0, 1, 2], 0, 63, ["s1"]],
    ["the middle of a row", [0, 1, 2], 1, 61, ["s0", "s2"]],
  ])(
    "opens %s leaving the edge of what stands beside it",
    (_, cols, at, percent, beside) => {
      const window = { width: 1020, height: 750 };
      const row = cols.map((col) => ({
        id: `s${col}`,
        x: col * 1520,
        y: 0,
        width: 1440,
        height: 900,
      }));
      const view = openView(row[at]!, window, row);
      expect(Math.round(view.z * 100)).toBe(percent);
      expect([...visible(view, row, window, 0)]).toEqual(
        [...beside, `s${at}`].sort(),
      );
      for (const id of beside) {
        const other = row.find((each) => each.id === id)!;
        const left = view.x + other.x * view.z;
        const seen =
          Math.min(window.width, left + other.width * view.z) -
          Math.max(0, left);
        expect(seen).toBeGreaterThanOrEqual(23.9);
      }
      expect(located(view, row, window)).toBe(`s${at}`);
    },
  );

  it("opens a phone screen in a row as it would alone", () => {
    expect(openView(screens[1]!, size, screens)).toEqual(
      openView(screens[1]!, size),
    );
  });

  it.each([
    ["beside the panel where a row would run under it", 12, true],
    ["centred where the panel covers no screen", 3, false],
  ])("fits a large Design %s", (_, length, moved) => {
    const window = { width: 1181, height: 820 };
    const row = Array.from({ length }, (_, at) => ({
      x: at * 470,
      y: 0,
      width: 390,
      height: 720,
    }));
    const tall = [...row, { x: 0, y: 4000, width: 390, height: 720 }];
    const view = fitAll(tall, [], window, PANEL_ROOM);
    const rightmost = Math.max(
      ...tall.map((s) => view.x + (s.x + s.width) * view.z),
    );
    expect(rightmost).toBeLessThanOrEqual(window.width - PANEL_ROOM);
    expect(view.x !== fitAll(tall, [], window).x).toBe(moved);
  });

  it("keeps the point under the pointer where it is while zooming", () => {
    const view = { x: 40, y: 60, z: 0.5 };
    const point = { x: 200, y: 260 };
    const zoomed = zoomTo(view, point, 2, screens, size);
    expect(zoomed.z).toBe(1);
    expect((point.x - zoomed.x) / zoomed.z).toBe((point.x - view.x) / view.z);
    expect((point.y - zoomed.y) / zoomed.z).toBe((point.y - view.y) / view.z);
    expect(zoomTo(view, point, 1000, screens, size).z).toBe(4);
    expect(zoomTo(view, point, 0.0001, screens, size).z).toBe(0.02);
  });

  it("never lets every screen leave the window", () => {
    const lost = keepInSight({ x: 90_000, y: -90_000, z: 1 }, screens, size);
    const shown = visible(lost, screens, size, 0);
    expect(shown.size).toBeGreaterThan(0);
  });

  it("names the screens within a margin of the window", () => {
    const view = openView(screens[0]!, size);
    expect([...visible(view, screens, size, 0)]).toEqual(["top0", "top1"]);
  });

  it("flies from one view to the other without swinging past them", () => {
    const from = { x: 0, y: 0, z: 0.25 };
    const to = { x: -300, y: -200, z: 1 };
    expect(between(from, to, 0)).toEqual(from);
    expect(between(from, to, 1)).toEqual(to);
    const half = between(from, to, 0.5);
    expect(half.z).toBeCloseTo(0.5);
    expect(half.x).toBeCloseTo(-100);
  });
});

it("keeps the open screen out from under a panel", () => {
  const size = { width: 860, height: 800 };
  const screen = { id: "a", x: 0, y: 0, width: 390, height: 844 };
  const plain = openView(screen, size, [screen]);
  const beside = openView(screen, size, [screen], PANEL_ROOM);
  const right = (view: typeof plain) => view.x + screen.width * view.z;
  expect(right(plain)).toBeGreaterThan(size.width - PANEL_ROOM);
  expect(right(beside)).toBeLessThanOrEqual(size.width - PANEL_ROOM);
});

describe("the open screen in a small window of 480 by 600", () => {
  const window = { width: 480, height: 520 };
  const row = [0, 1, 2].map((at) => ({
    id: `s${at}`,
    x: at * 470,
    y: 0,
    width: 390,
    height: 720,
  }));

  it("stands whole above the field and its line, at 47%", () => {
    const view = openView(row[1]!, window, row);
    expect(Math.round(view.z * 100)).toBe(47);
    // The field and its line take the lower 129 px.
    expect(view.y + row[1]!.height * view.z).toBeLessThanOrEqual(520 - 129);
  });

  it("stands at 97% with the conversation open, which holds the field", () => {
    const canvas = { width: 780, height: 820, talking: true };
    const view = openView(row[1]!, canvas, row);
    expect(Math.round(view.z * 100)).toBe(97);
    expect(view.x + (row[1]!.x + 195) * view.z).toBeCloseTo(390);
  });

  it("shows Payment at 325 by 600 beside Discussion in a 1024px window", () => {
    const canvas = { width: 408, height: 720, talking: true };
    const view = openView(row[1]!, canvas, row);
    expect(view.y).toBeCloseTo(44);
    expect(view.z * 390).toBeCloseTo(325);
    expect(view.z * 720).toBeCloseTo(600);
    expect(view.x + (row[1]!.x + 195) * view.z).toBeCloseTo(204);
  });

  it("centres Payment in the Chat tab without shrinking it to expose both neighbours", () => {
    const size = { width: 519, height: 744, besideChat: true };
    const view = openView(row[1]!, size, row);
    expect(view.y).toBeCloseTo(44);
    expect(view.z * 720).toBeCloseTo(628);
    expect(view.x + (row[1]!.x + 195) * view.z).toBeCloseTo(size.width / 2);
    expect(view.z).toBe(openView(row[1]!, size).z);
  });

  it("takes the room of the field beside a Chat, which has only the line", () => {
    const view = openView(row[1]!, { ...window, besideChat: true }, row);
    expect(Math.round(view.z * 100)).toBe(56);
  });
});
