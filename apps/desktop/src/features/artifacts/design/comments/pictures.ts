/**
 * Pictures and sketches added in the field, by Design. Kept like the typed words, so that
 * leaving the canvas loses nothing, and taken along by every Send from the canvas.
 */
import {
  useRef,
  useState,
  useSyncExternalStore,
  type ClipboardEvent,
  type RefObject,
} from "react";
import { useChatClient } from "@/features/chats/client";
import {
  ComposerAttachments,
  pastedFiles,
} from "@/features/chats/composer-attachments";
import { ComposerDraft } from "@/features/chats/drafts";
import {
  readLinuxClipboardImage,
  redactedLinuxPaste,
} from "@/features/chats/linux-clipboard";
import { useChatFileDrop } from "@/features/chats/use-chat-file-drop";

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

/** `row` is the field, which takes a dropped file. */
export function useFieldPictures(
  artifactId: string,
  row: RefObject<HTMLElement | null>,
) {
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
  const drop = useChatFileDrop(row, true, client, draft);
  /** WebKitGTK hides a copied picture from the page; this chooser reads it. */
  const linuxPicker = useRef<HTMLInputElement>(null);
  const onPaste = (event: ClipboardEvent) => {
    const files = pastedFiles(event.clipboardData);
    if (files.length) {
      event.preventDefault();
      attachments.add(files);
    } else if (
      linuxPicker.current &&
      event.isTrusted &&
      redactedLinuxPaste(event.clipboardData)
    ) {
      attachments.addClipboardImage(
        readLinuxClipboardImage(linuxPicker.current),
      );
    }
  };
  return {
    attachments,
    items,
    linuxPicker,
    failure: drop.failure,
    /** What the field listens to. */
    field: {
      ...drop.props,
      onPaste,
      "data-over": drop.over ? "" : undefined,
    },
  };
}
