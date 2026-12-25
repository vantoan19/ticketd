/** How a place in one member of an Artifact version is named. */
import { formatTime } from "@/features/discussions/media-time";
import { placeName, placeWords } from "@/features/discussions/place-words";
import type { Discussion, FileLocator } from "@/lib/api/discussions";

/** Discussions on the same words, page, moment or region share a place. */
export function placeKey(item: Discussion) {
  const pinned = item.file?.pinned;
  return JSON.stringify([pinned?.artifact, placeIdentity(pinned?.locator)]);
}

/** What makes two places in one member the same, whichever point was clicked. */
export function placeIdentity(locator: FileLocator | undefined) {
  if (locator?.kind === "design") {
    const { selector, x, y, width, height } = locator;
    return [
      locator.kind,
      locator.state ?? locator.screen,
      selector ?? [x, y, width, height],
    ];
  }
  if (locator?.kind === "slide") return [locator.kind, locator.id];
  return locator;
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
  if (locator.kind === "design")
    return locator.control && words ? `“${words}”` : words;
  if (locator.kind === "cells") return `${locator.sheet} · ${locator.range}`;
  if (locator.kind === "unread") return words || placeName(locator);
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
