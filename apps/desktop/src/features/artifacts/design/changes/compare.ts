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

const nameOf = (part: HtmlPreviewElement) => part.name ?? part.words;

/** The sort of part a name says it is, as the page's script words it. */
const kindOf = (name: string) =>
  /^(Button|Field|Option|Picture|Box)$| (button|field|option|link|card)$|^Title “|^“/.exec(
    name,
  )?.[0] ?? "";

/** Whether only the address says that `part` is the one the pin was made on. */
export const reworded = (place: DesignPlace, part: HtmlPreviewElement) =>
  nameOf(part) !== place.words;

/**
 * Where a pin's part is on this page: the only part of its kind with its words, else
 * the part of its kind at its address while no other has those words. Else none.
 * `was` is the page the pin was made on: words that stood there belong to their own
 * part, so a neighbour that moved up does not take the pin.
 */
export function partFor(
  place: DesignPlace,
  parts: HtmlPreviewElement[],
  was: HtmlPreviewElement[] = [],
) {
  if (!place.selector || !place.words) return null;
  const named = parts.filter(
    (part) => nameOf(part) === place.words && part.control === place.control,
  );
  if (named.length === 1) return named[0]!;
  const there = parts.find((part) => part.selector === place.selector);
  if (!there || there.control !== place.control) return null;
  if (kindOf(nameOf(there)) !== kindOf(place.words)) return null;
  if (!reworded(place, there)) return there;
  // Several with the same words: only the one at the address can be told apart.
  const taken = was.some(
    (part) => nameOf(part) === nameOf(there) && part.control === there.control,
  );
  return named.length || taken ? null : there;
}
