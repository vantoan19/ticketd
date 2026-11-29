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
  const { value } = useRead(ticketTagVocabularyRead, enabled ? null : skip);
  return useMemo(() => {
    const vocabulary = tagVocabularyForCollection(value, collection);
    return { ...ticketTagDisplay(vocabulary), vocabulary };
  }, [collection, value]);
}

/** Let an accessory or a layer opened from it handle Escape before the library. */
export function isLibraryRowTagEscape(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    !!(
      target.closest(
        "[data-library-row-time], [data-library-tag-preview], [data-library-tag-filter]",
      ) || target.ownerDocument.querySelector("[data-library-tag-overflow]")
    )
  );
}

/** One Tab stop on the row; Left and Right visit its secondary controls. */
export function handleLibraryRowTagNavigation(
  event: KeyboardEvent<HTMLElement>,
) {
  if (
    event.defaultPrevented ||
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
  const target = event.target;
  if (!(target instanceof HTMLElement)) return;
  const row = target.closest("[data-library-tag-row]");
  const start = row?.querySelector<HTMLElement>("[data-library-row-start]");
  if (!start || !row) return;
  if (event.key === "Escape") {
    if (target === start || !isLibraryRowTagEscape(target)) return;
    // Radix closes the open tag tooltip without moving off its trigger.
    if (
      target.matches('[data-state$="-open"]') ||
      target.getAttribute("aria-expanded") === "true"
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
