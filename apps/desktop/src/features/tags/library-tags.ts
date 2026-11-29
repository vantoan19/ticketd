import { useMemo, type KeyboardEvent } from "react";
import {
  tagVocabularyForCollection,
  type TagCollection,
} from "@/lib/api/ticket-tag-groups";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import { ticketTagDisplay } from "@/features/tickets/ticket-tag-display";

/** Index the Workspace vocabulary once for the library or reader using it. */
export function useLibraryTagDisplay(
  collection: TagCollection,
  enabled = true,
) {
  const { value, failure, retry } = useRead(
    ticketTagVocabularyRead,
    enabled ? null : skip,
  );
  const display = useMemo(() => {
    const vocabulary = tagVocabularyForCollection(value, collection);
    return { ...ticketTagDisplay(vocabulary), vocabulary };
  }, [collection, value]);
  return { ...display, failure, retry };
}

/** Let an accessory or a layer opened from it handle Escape before the library. */
export function isLibraryRowTagEscape(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    !!(
      target.closest(
        "[data-library-row-time], [data-library-tag-preview], [data-library-overlay]",
      ) || target.ownerDocument.querySelector("[data-library-tag-overflow]")
    )
  );
}

/** One Tab stop on the row; Left and Right visit its secondary controls. */
export function handleLibraryRowTagNavigation(
  event: KeyboardEvent<HTMLElement>,
) {
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  // Radix can dismiss the timestamp tooltip during capture. Escape still
  // returns focus to the row if the timestamp is where focus stayed.
  const escapeFromTime =
    event.key === "Escape" &&
    target.matches("[data-library-row-time]") &&
    target.ownerDocument.activeElement === target;
  if (
    (event.defaultPrevented && !escapeFromTime) ||
    event.altKey ||
    event.ctrlKey ||
    event.metaKey ||
    event.shiftKey
  )
    return;
  if (
    event.key !== "ArrowRight" &&
    event.key !== "ArrowLeft" &&
    event.key !== "Escape"
  )
    return;
  const row = target.closest("[data-library-tag-row]");
  const start = row?.querySelector<HTMLElement>("[data-library-row-start]");
  if (!start || !row) return;
  if (event.key === "Escape") {
    if (target === start || !isLibraryRowTagEscape(target)) return;
    // Give open tag disclosures the first Escape and leave focus on the tag.
    if (
      !escapeFromTime &&
      (target.matches('[data-state$="-open"]') ||
        target.getAttribute("aria-expanded") === "true")
    )
      return;
    start.focus();
  } else {
    const controls = [
      start,
      ...row.querySelectorAll<HTMLElement>(
        "[data-library-row-time], .library-tag-visible :is(button, [tabindex='-1'])",
      ),
    ];
    const index = controls.indexOf(target);
    if (index < 0 || (index === 0 && event.key === "ArrowLeft")) return;
    controls[index + (event.key === "ArrowRight" ? 1 : -1)]?.focus();
  }
  event.preventDefault();
  event.stopPropagation();
}
