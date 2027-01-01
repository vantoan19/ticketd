import type {
  ChangedFile,
  ChatAttachment,
  LinkedRecord,
  ItemOf,
  TranscriptItem,
} from "@/features/chats/client";
import {
  ATTACHMENT_LINK_PREFIX,
  markdownFileDestinations,
} from "@/features/markdown/attachment-order";
import type { Attachment } from "@/lib/api/attachments";
import { createContext } from "react";
import type { OpenChatFile } from "./chat-file-tabs";
import type { TabTarget } from "@/features/tabs/owner-tabs";

/**
 * What a transcript's file names need from their Chat: its folder's name, and how
 * to open a file the harness named (relative to that folder). Without `open` a
 * name is plain text.
 */
export type ChatFiles = {
  folder: string;
  chatId?: string;
  folderPath?: string;
  preview?: OpenChatFile;
  linkedFiles?: (source: string) => ReadonlyMap<string, TabTarget>;
  /** Fails with a `gone` ChatError when the file is no longer there. */
  open?: (path: string) => Promise<void>;
  /** A step's whole output by its tool call, for a row that carries only its end. */
  output?: (toolId: string) => Promise<string | null>;
};
export const ChatFilesContext = createContext<ChatFiles>({ folder: "" });

/** The Chat's linked records, so a sent message's mentions stay links, and which are in the trash. */
export const SentLinksContext = createContext<{
  links: LinkedRecord[];
  trashed: string[];
}>({ links: [], trashed: [] });

/** Admit image paths as data for the host's Chat-folder-scoped reader. */
export function localChatImagePath(source: string) {
  try {
    const path = decodeURIComponent(source);
    if (!path || path.startsWith("//")) return null;
    if (/^[a-z][a-z0-9+.-]*:/i.test(path) && !/^[a-z]:[/\\]/i.test(path))
      return null;
    return path;
  } catch {
    return null;
  }
}

/**
 * A path as its folder and its file name, cut from the start: a long folder keeps its
 * last parts behind "…/", and the name is never cut. `folder` ends in "/" (or is empty
 * for a bare name), so `folder + name` reads as the path.
 */
export function splitPath(
  path: string,
  max = 48,
): { folder: string; name: string } {
  const whole = path.length > 1 ? path.replace(/\/+$/, "") : path;
  const at = whole.lastIndexOf("/");
  const name = whole.slice(at + 1);
  const folder = whole.slice(0, at + 1);
  if (whole.length <= max || !folder) return { folder, name };
  // Keep the folder's last parts that fit beside the name and the "…/".
  const room = max - name.length - 2;
  const parts = folder.split("/").filter(Boolean);
  let kept = "";
  for (let i = parts.length - 1; i >= 0; i -= 1) {
    const next = `${parts[i]}/${kept}`;
    if (next.length > room) break;
    kept = next;
  }
  return { folder: `…/${kept}`, name };
}

/** Step labels keep paths short enough to show two on one line. */
export function splitStepPath(path: string) {
  return splitPath(path, 36);
}

export { scopeIsPath } from "@/features/chats/scope-path";

/**
 * The end of a name that always shows, so its extension survives: the extension
 * (at most twelve characters), or the last six of a name without one. Short of
 * room a file name gives way to "…" plus this, never less.
 */
export const tailLength = (name: string) => {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? Math.min(12, name.length - dot) : 6;
};

type LinkedMessage = ItemOf<"response"> | ItemOf<"reasoning">;
type LinkedFiles = ReadonlyMap<string, TabTarget>;
const fileDestinations = new WeakMap<LinkedMessage, LinkedFiles>();

function isLinkedMessage(item: TranscriptItem): item is LinkedMessage {
  return item.kind === "response" || item.kind === "reasoning";
}

/** The previewable links in one Markdown message, in their reading order. */
export function linkedMessageFiles(
  source: string,
  items?: readonly TranscriptItem[],
): LinkedFiles {
  // A displayed response can join several raw items. Only reuse exact text.
  const item = items?.find(
    (item): item is LinkedMessage =>
      isLinkedMessage(item) && item.text === source,
  );
  const cached = item && fileDestinations.get(item);
  if (cached) return cached;
  const links = new Map<string, TabTarget>();
  for (const { url, label, image } of markdownFileDestinations(source)) {
    if (url.startsWith(ATTACHMENT_LINK_PREFIX)) {
      if (!links.has(url))
        links.set(url, {
          kind: "attachment",
          title: label || "Attachment",
          target: { uri: url },
        });
    } else if (image) {
      const path = localChatImagePath(url);
      if (path && !path.split(/[/\\]/).includes("..") && !links.has(path))
        links.set(path, {
          kind: "image",
          path,
          title: label || path.split(/[/\\]/).at(-1) || path,
        });
    }
  }
  if (item) fileDestinations.set(item, links);
  return links;
}

import { turnChangesScope } from "./chat-file-tabs";

export function conversationFiles(
  items: readonly TranscriptItem[],
  includeMarkdown = true,
) {
  const files = new Map<
    string,
    { file: ChangedFile; reportId: string; scope: string }
  >();
  const attachments = new Map<string, ChatAttachment>();
  const images = new Map<string, Attachment>();
  const links = new Map<string, TabTarget>();
  const sources = new Map<string, LinkedFiles>();
  for (const item of items) {
    if (item.kind === "files")
      for (const file of item.files)
        files.set(file.open_path, {
          file,
          reportId: item.id,
          scope: turnChangesScope(item.turn_id, item.owner, item.id),
        });
    if (item.kind === "user") {
      for (const file of item.attachments ?? []) attachments.set(file.id, file);
      for (const image of item.images ?? []) images.set(image.id, image);
    }
    if (includeMarkdown && isLinkedMessage(item) && item.text) {
      const linked =
        fileDestinations.get(item) ??
        sources.get(item.text) ??
        linkedMessageFiles(item.text);
      fileDestinations.set(item, linked);
      sources.set(item.text, linked);
      for (const [key, target] of linked)
        if (!links.has(key)) links.set(key, target);
    }
  }
  return {
    files: [...files.values()],
    attachments: [...attachments.values()],
    images: [...images.values()],
    links: [...links.entries()],
  };
}

/** Filters markdown file links so inline workspace images already listed in the rail aren't duplicated. */
export function filterLinkedFiles(
  links: readonly [string, TabTarget][],
  images: readonly Attachment[],
  workspace: string | undefined,
): [string, TabTarget][] {
  if (!workspace || images.length === 0) return [...links];
  const knownImages = new Set(
    images.map((file) => `${ATTACHMENT_LINK_PREFIX}${workspace}/${file.id}`),
  );
  return links.filter(([key]) => !knownImages.has(key));
}

/** A long file name is cut in its middle, so it keeps its ending. */
export function cutName(name: string) {
  if (name.length <= 25) return name;
  // A run of dots can be the whole name; the start always keeps its share.
  const tail = Math.min((name.match(/(\.\w+)+$/)?.[0].length ?? 0) + 5, 16);
  return `${name.slice(0, 24 - tail)}…${name.slice(-tail)}`;
}
