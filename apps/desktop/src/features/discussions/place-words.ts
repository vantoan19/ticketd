/** How a place in a File is named and quoted. */
import type { FileLocator } from "@/lib/api/discussions";
import { formatTime } from "./media-time";

export function placeName(locator: FileLocator) {
  if (locator.kind === "time") return formatTime(locator);
  if (locator.kind === "pdf_region") return `Page ${locator.page}`;
  if (locator.kind === "html_passage") return locator.heading || locator.page;
  return "Whole File";
}

export function placeWords(locator: FileLocator) {
  if (locator.kind === "pdf_region") return locator.excerpt;
  if (locator.kind === "html_passage") return locator.quote;
  return "";
}
