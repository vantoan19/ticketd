import { g, type Infer } from "@/lib/wire-guard";
import { ChatError, type ChatClient } from "./client";
import { LineCommentSendError } from "./comment-anchors";
import { attachments } from "@/lib/api/attachments";

const source = g.union([
  g.object({ kind: g.literal("file"), path: g.string(), revision: g.string() }),
  g.object({ kind: g.literal("sent"), id: g.string(), name: g.string() }),
  g.object({
    kind: g.literal("managed"),
    workspace: g.string(),
    id: g.string(),
    name: g.string(),
    revision: g.string(),
  }),
]);
const offset = g
  .number()
  .refine((value) => Number.isSafeInteger(value) && value >= 0);

export const selectionCommentAnchor = g.object({
  source,
  recipient: g.string().nullable(),
  location: g.union([
    g.object({
      kind: g.literal("cells"),
      sheet: g.string(),
      range: g
        .string()
        .refine((value) => /^[A-Z]+[1-9]\d*(?::[A-Z]+[1-9]\d*)?$/.test(value)),
    }),
    g
      .object({
        kind: g.literal("words"),
        page: offset.refine((page) => page > 0).nullable(),
        start: offset,
        end: offset,
      })
      .refine(({ start, end }) => end > start),
  ]),
  excerpt: g.string().optional(),
});

export type SelectionCommentAnchor = Infer<typeof selectionCommentAnchor>;

export function selectionCommentLabel(
  location: SelectionCommentAnchor["location"],
) {
  return location.kind === "cells"
    ? `${location.sheet} · ${location.range}`
    : location.page === null
      ? "Selected words"
      : `Page ${location.page} · Selected words`;
}

export function selectionCommentSource({
  source,
  location,
}: SelectionCommentAnchor) {
  return `${source.kind === "file" ? source.path : source.name} · ${selectionCommentLabel(location)}`;
}

export async function revalidateSelectionComments(
  client: ChatClient,
  chatId: string,
  quotes: readonly { selection?: SelectionCommentAnchor | undefined }[],
  recipient?: string,
) {
  const sources = new Map<string, SelectionCommentAnchor["source"]>();
  for (const { selection } of quotes) {
    if (!selection) continue;
    if (selection.recipient !== (recipient ?? null))
      throw new LineCommentSendError(
        "The recipient changed. Remove the comment or address the original recipient.",
      );
    sources.set(JSON.stringify(selection.source), selection.source);
  }
  try {
    for (const source of sources.values()) {
      if (source.kind === "file")
        await client.checkFileCommentRevision(
          chatId,
          source.path,
          source.revision,
        );
      else if (source.kind === "sent")
        await client.attachmentPreview(chatId, source.id);
      else {
        const facts = await attachments.preview(
          source.workspace,
          source.id,
          true,
        );
        if (
          !["available", "unsupported"].includes(facts.status) ||
          facts.attachment.kind !== "local_snapshot" ||
          facts.attachment.locator !== source.revision
        )
          throw new LineCommentSendError(
            "The original file changed or is unavailable. Open it and add the comment again, or remove the comment.",
          );
      }
    }
  } catch (error) {
    if (error instanceof ChatError)
      throw new LineCommentSendError(error.message);
    throw error;
  }
}
