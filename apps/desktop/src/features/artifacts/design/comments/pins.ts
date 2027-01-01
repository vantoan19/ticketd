/** Which pins stand as one, and where, at the zoom the canvas rests at. */
import type { PlaceMark } from "../../preview-discussion";
import type { Size } from "./part";

/** A pin's width and height on the glass. */
export const PIN = 26;
/** Two pins closer than this would lie over each other. */
const CLOSE = PIN + 2;
const PARTS = 10_000;

export const restZoom = (view: string) => (parseFloat(view) || 100) / 100;

export type PinItem = { id: string; words: string; number?: number };

export function clusterPins(pins: PlaceMark[], screen: Size, zoom: number) {
  const groups: {
    at: { x: number; y: number };
    marks: PlaceMark[];
    left: number;
    top: number;
    shift: number;
  }[] = [];
  for (const mark of pins) {
    const { locator } = mark;
    if (locator.kind !== "design") continue;
    const left = (locator.x + locator.width) / PARTS;
    const top = locator.y / PARTS;
    const y = top * screen.height * zoom;
    // A part at the top of its screen keeps its pin below the screen's name.
    const shift = Math.max(0, PIN / 2 + 2 - y);
    const at = { x: left * screen.width * zoom, y: y + shift };
    const near = groups.find(
      (group) => Math.hypot(group.at.x - at.x, group.at.y - at.y) < CLOSE,
    );
    if (near) near.marks.push(mark);
    else
      groups.push({
        at,
        marks: [mark],
        left: left * 100,
        top: top * 100,
        shift,
      });
  }
  return groups.map(({ marks, left, top, shift }) => {
    const [first] = marks as [PlaceMark, ...PlaceMark[]];
    const count = marks.reduce((sum, mark) => sum + mark.count, 0);
    const waits = marks.every((mark) => mark.waits);
    const words = first.locator.kind === "design" ? first.locator.words : "";
    const items: PinItem[] = marks.flatMap((mark) => mark.items ?? []);
    return {
      id: first.id,
      left,
      top,
      shift,
      items,
      waits,
      fresh: marks.some((mark) => mark.fresh),
      working: marks.some((mark) => mark.working),
      current: marks.some((mark) => mark.current),
      asker: marks.length === 1 ? first.asker : undefined,
      text: count > 1 ? count : first.number,
      label:
        (marks.length === 1 && first.asker
          ? `${first.asker} asks${words ? ` about ${words}` : ""}`
          : marks.length > 1
            ? `${count} comments here`
            : `Comment ${first.number} on ${words || "a region"}${
                count > 1 ? `, ${count} open` : ""
              }`) + (waits ? ". Waits for Send" : ""),
    };
  });
}
