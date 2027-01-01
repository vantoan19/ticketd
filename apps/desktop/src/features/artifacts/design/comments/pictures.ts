/**
 * Pictures and sketches added in the field, by Design. Kept like the typed words, so that
 * leaving the canvas loses nothing, and taken along by every Send from the canvas.
 */
import { useState, useSyncExternalStore } from "react";
import { useChatClient } from "@/features/chats/client";
import { ComposerAttachments } from "@/features/chats/composer-attachments";
import { ComposerDraft } from "@/features/chats/drafts";

/** A Chat draft for its attachments alone, which the Chat's drop code takes as it is. */
const held = new Map<string, ComposerDraft>();

/**
 * What a Send takes along now, or null while one of them is not ready. `sent` takes
 * exactly these out: what was added while they went stays.
 */
export function takePictures(artifactId: string) {
  const attachments = held.get(artifactId)?.attachments;
  const items = attachments?.snapshot() ?? [];
  const files = items.flatMap((item) =>
    item.state === "ready" ? [item.content] : [],
  );
  if (files.length !== items.length) return null;
  return {
    files,
    sent: () => attachments?.remove(new Set(items.map((item) => item.id))),
  };
}

export function useFieldPictures(artifactId: string) {
  const client = useChatClient();
  const [made] = useState(
    () => new ComposerDraft(new ComposerAttachments(client.captureAttachment)),
  );
  const draft = held.get(artifactId) ?? made;
  if (!held.has(artifactId)) held.set(artifactId, draft);
  const { attachments } = draft;
  const items = useSyncExternalStore(
    attachments.subscribe,
    attachments.snapshot,
  );
  return { client, draft, attachments, items };
}
