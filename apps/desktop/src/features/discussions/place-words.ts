/** How a place in a File is named and quoted. */
import type { FileLocator } from "@/lib/api/discussions";
import { formatTime } from "./media-time";

export function placeName(locator: FileLocator) {
  if (locator.kind === "image_region") return "Region";
  if (locator.kind === "time") return formatTime(locator);
  if (locator.kind === "pdf_region") return `Page ${locator.page}`;
  if (locator.kind === "html_passage") return locator.heading || locator.page;
  if (locator.kind === "design") return locator.title;
  if (locator.kind === "slide") return `Slide ${locator.number}`;
  if (locator.kind === "cells") return locator.sheet;
  if (locator.kind === "unread") return "A place in the File";
  return "Whole File";
}

export function placeWords(locator: FileLocator) {
  if (locator.kind === "pdf_region") return locator.excerpt;
  if (locator.kind === "html_passage") return locator.quote;
  if (locator.kind === "design") return locator.words || "Region";
  if (locator.kind === "slide") return locator.title;
  if (locator.kind === "cells") return locator.range;
  if (locator.kind === "unread") return locator.words;
  return "";
}
