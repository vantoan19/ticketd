/** How a place in one member of an Artifact version is named. */
import { formatTime } from "@/features/discussions/media-time";
import { placeName, placeWords } from "@/features/discussions/place-words";
import type { Quote } from "@/features/discussions/PanelShell";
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

const saidThere = (words: string) => `“${words}”`;

function placeTitle(locator: FileLocator) {
  const words = placeWords(locator);
  if (locator.kind === "html_passage" && words) return saidThere(words);
  if (locator.kind === "whole") return "Whole File";
  if (locator.kind === "design")
    return locator.control && words ? saidThere(words) : words;
  if (locator.kind === "cells") return `${locator.sheet} · ${locator.range}`;
  if (locator.kind === "unread") return words || placeName(locator);
  return placeName(locator);
}

/** A place's heading in the list. */
export function placeHeading(item: Discussion) {
  const pinned = item.file?.pinned;
  return pinned ? placeTitle(pinned.locator) : "Discussion";
}

/** The version a place is in, and which of a Design's screens. */
export function placeSource(
  title: string,
  number: number | null | undefined,
  locator: FileLocator,
  member?: string | false,
) {
  return [
    title,
    number && `v${number}`,
    member,
    locator.kind === "design" && locator.title,
  ]
    .filter(Boolean)
    .join(" · ");
}

/** A place over its thread. Only words found there take quotation marks. */
export function placeQuote(
  locator: FileLocator,
): Pick<Quote, "text" | "plain"> {
  if (locator.kind === "whole") return {};
  const text =
    locator.kind === "time"
      ? formatTime(locator).replace("–", " – ")
      : locator.kind === "pdf_region" && locator.excerpt
        ? saidThere(locator.excerpt)
        : placeTitle(locator);
  return { text, plain: true };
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
