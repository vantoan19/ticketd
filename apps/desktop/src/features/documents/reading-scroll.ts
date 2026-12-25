/** How the reader scrolls to a place on its own: smoothly, unless the person asked for less motion. */
export function readingScrollBehavior(): ScrollBehavior {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches
    ? "auto"
    : "smooth";
}

/** Brings the next changed passage below the top of the reader, then starts over. */
export function showNextChange(reader: HTMLElement | null) {
  if (!reader) return;
  const first = [...reader.querySelectorAll("[data-changed]")].filter(
    (block) =>
      /^H\d$/.test(block.tagName) ||
      !block.previousElementSibling?.hasAttribute("data-changed"),
  );
  const top = reader.getBoundingClientRect().top + 120;
  const next =
    first.find((block) => block.getBoundingClientRect().top > top + 8) ??
    first[0];
  if (next)
    reader.scrollBy({
      top: next.getBoundingClientRect().top - top,
      behavior: window.matchMedia?.("(prefers-reduced-motion: reduce)").matches
        ? "auto"
        : "smooth",
    });
}
