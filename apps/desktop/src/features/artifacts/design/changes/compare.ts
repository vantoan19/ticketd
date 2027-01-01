/** What two versions of one page have in common, part by part. */
import type {
  HtmlPreviewElement,
  HtmlPreviewPart,
} from "@/features/attachments/html-preview-bridge";
import type { DesignPlace } from "../design-comments";

const signature = (part: HtmlPreviewPart) =>
  `${part.tag}\n${part.words}\n${part.look}`;

/**
 * The outermost parts of `after` that `before` did not have with the same tag, words
 * and look. A part that only holds old ones is looked into, not named itself.
 */
export function newParts(before: HtmlPreviewPart[], after: HtmlPreviewPart[]) {
  const seen = new Set(before.map(signature));
  const children = after.map((): number[] => []);
  const roots: number[] = [];
  after.forEach(({ parent }, at) => (children[parent] ?? roots).push(at));
  // A part is listed after the one that holds it, so one pass from the end tells
  // which of them hold something old that has words.
  const holdsOld = after.map(() => false);
  for (let at = after.length - 1; at >= 0; at--) {
    const { parent, words } = after[at]!;
    if (
      parent >= 0 &&
      (holdsOld[at] || (words && seen.has(signature(after[at]!))))
    )
      holdsOld[parent] = true;
  }
  const found: HtmlPreviewPart[] = [];
  const walk = (at: number) => {
    const part = after[at]!;
    // What is inside an old part can still look different than before.
    if (seen.has(signature(part)) || holdsOld[at]) children[at]!.forEach(walk);
    else found.push(part);
  };
  roots.forEach(walk);
  return found;
}

/**
 * Where a part's outline stands, with `room` around it: cut at the edges of the
 * screen, and none for a part that is wholly outside it.
 */
export function framed(
  part: { x: number; y: number; width: number; height: number },
  screen: { width: number; height: number },
  room: number,
) {
  if (
    part.x >= screen.width ||
    part.y >= screen.height ||
    part.x + part.width <= 0 ||
    part.y + part.height <= 0
  )
    return null;
  const left = Math.max(0, part.x - room);
  const top = Math.max(0, part.y - room);
  return {
    left,
    top,
    width: Math.min(screen.width, part.x + part.width + room) - left,
    height: Math.min(screen.height, part.y + part.height + room) - top,
  };
}

/**
 * The one part on this page that a pin's address and words fit, or none when there
 * is no such part or more than one.
 */
export function partFor(place: DesignPlace, parts: HtmlPreviewElement[]) {
  if (!place.selector || !place.words) return null;
  const named = parts.filter(
    (part) => (part.name ?? part.words) === place.words,
  );
  const there = named.find((part) => part.selector === place.selector);
  if (there) return there;
  return named.length === 1 ? named[0]! : null;
}
