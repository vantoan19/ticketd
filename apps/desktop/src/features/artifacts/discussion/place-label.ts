/** How a place in one member of an Artifact version is named. */
import { formatTime } from "@/features/discussions/media-time";
import { placeName, placeWords } from "@/features/discussions/place-words";
import type { Discussion } from "@/lib/api/discussions";

/** Discussions on the same words, page, moment or region share a place. */
export function placeKey(item: Discussion) {
  const pinned = item.file?.pinned;
  return JSON.stringify([pinned?.artifact, pinned?.locator]);
}

/** A place's heading in the list. */
export function placeHeading(item: Discussion) {
  const pinned = item.file?.pinned;
  if (!pinned) return "Discussion";
  const { locator } = pinned;
  if (locator.kind === "image_region") return "Region";
  if (locator.kind === "time") return formatTime(locator);
  const words = placeWords(locator);
  if (locator.kind === "html_passage" && words) return `“${words}”`;
  if (locator.kind === "whole") return "Whole File";
  return placeName(locator);
}

export type Place = {
  key: string;
  number: number;
  /** The first discussion of the place names it. */
  first: Discussion;
  open: Discussion[];
  resolved: Discussion[];
};

/** Places in the order they were first discussed. */
export function placesOf(items: Discussion[]): Place[] {
  const places = new Map<string, Place>();
  for (const item of items) {
    const key = placeKey(item);
    let place = places.get(key);
    if (!place) {
      place = {
        key,
        number: places.size + 1,
        first: item,
        open: [],
        resolved: [],
      };
      places.set(key, place);
    }
    (item.resolved_at ? place.resolved : place.open).push(item);
  }
  return [...places.values()];
}
