/**
 * The words a Chat draft is given about selected Artifact feedback. Each reference
 * names the Artifact, the exact version (in its link), the File and the place. A File
 * that cannot be opened here gives its comments and nothing of its contents.
 */
import type { ComposerDraft } from "@/features/chats/drafts";
import { placeName, placeWords } from "@/features/discussions/place-words";
import type { ArtifactFeedback } from "@/lib/api/artifact-feedback";

export const UNAVAILABLE = "Not available on this computer";

/** "Checkout flow · v3", with who saved it where another version is also v3. */
export function versionName(item: ArtifactFeedback) {
  return [item.title, `v${item.number}`, item.saved_by]
    .filter(Boolean)
    .join(" · ");
}

/** A reference in one line, as the person picks it. */
export function referenceLabel(item: ArtifactFeedback) {
  const { locator } = item;
  return [
    versionName(item),
    !item.primary && item.member,
    locator &&
      locator.kind !== "whole" &&
      (locator.kind === "image_region" ? "Region" : placeName(locator)),
  ]
    .filter(Boolean)
    .join(" · ");
}

/** The words or place under a reference's name, with how much was said about it. */
export function referenceSummary(item: ArtifactFeedback) {
  const { locator } = item;
  const words = locator ? placeWords(locator) : "";
  const place = !locator
    ? UNAVAILABLE
    : words
      ? `“${words}”`
      : locator.kind === "image_region"
        ? "Region"
        : placeName(locator);
  const own = item.comments.filter((comment) => !comment.agent).length;
  const count = own || item.comments.length;
  return `${place} · ${count} ${count === 1 ? "comment" : "comments"}`;
}

function reference(item: ArtifactFeedback) {
  const words = item.locator ? placeWords(item.locator) : "";
  return [
    referenceLabel(item),
    item.link,
    `File: ${item.member}`,
    !item.available && UNAVAILABLE,
    words && `Place: “${words}”`,
    ...item.comments.map(
      (comment) => `${comment.agent ?? "You"}: ${comment.body}`,
    ),
  ]
    .filter(Boolean)
    .join("\n");
}

export function draftText(message: string, items: ArtifactFeedback[]) {
  return [message.trim(), ...items.map(reference)].filter(Boolean).join("\n\n");
}

/** Adds to what the composer already holds, and sends nothing. */
export function appendToDraft(draft: ComposerDraft, text: string) {
  const { text: before, tokens } = draft.snapshot();
  return before.trim()
    ? draft.setText(`${before}\n\n${text}`, tokens)
    : draft.setText(text, []);
}
