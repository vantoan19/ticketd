/** Where each screen and state of a Design stands on the canvas. */
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import { destinationsOf, lanesOf, OTHER_LANE } from "../design-model";

export type Rect = { x: number; y: number; width: number; height: number };
export type PlacedScreen = Rect & { id: string };
export type PlacedTitle = { id: string; title: string; x: number; y: number };

const GAP = 80;
/** Between the rows of one section, and between sections, which have a title. */
const ROW_GAP = 230;
const SECTION_GAP = 280;
const PER_ROW = 12;
/** A title's place above its first row. */
const TITLE_RISE = 20;

/** One section per flow, then the rest; a destination stands where it is first named. */
export function arrange(design: ArtifactDesign) {
  const destinations = destinationsOf(design);
  const screens: PlacedScreen[] = [];
  const titles: PlacedTitle[] = [];
  const placed = new Set<string>();
  /** The same order and grouping, for a list of the screens. */
  const listed: { title: string; ids: string[] }[] = [];
  const sections = design.flows.length
    ? lanesOf(design)
    : [{ id: OTHER_LANE, title: "", steps: [...destinations.keys()] }];
  let bottom: number | null = null;
  for (const section of sections) {
    const own = section.steps.filter((id) => {
      if (placed.has(id) || !destinations.has(id)) return false;
      placed.add(id);
      return true;
    });
    if (!own.length) continue;
    listed.push({ title: section.title, ids: own });
    let y: number = bottom === null ? 0 : bottom + SECTION_GAP;
    if (section.title)
      titles.push({
        id: section.id,
        title: section.title,
        x: 0,
        y: y - TITLE_RISE,
      });
    for (let start = 0; start < own.length; start += PER_ROW) {
      if (start) y = bottom! + ROW_GAP;
      let x = 0;
      let tallest = 0;
      for (const id of own.slice(start, start + PER_ROW)) {
        const { width, height } = destinations.get(id)!.screen;
        screens.push({ id, x, y, width, height });
        x += width + GAP;
        tallest = Math.max(tallest, height);
      }
      bottom = y + tallest;
    }
  }
  return { screens, titles, sections: listed };
}
