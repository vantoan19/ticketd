import { g, type Infer } from "@/lib/wire-guard";
import { ChatError, type ChatClient } from "./client";
import type { Quote } from "./quotes";

const source = g.union([
  g.object({ kind: g.literal("file"), path: g.string() }),
  g.object({
    kind: g.literal("diff"),
    path: g.string(),
    toolId: g.string().nullable(),
  }),
  g.object({
    kind: g.literal("comparison"),
    toolId: g.string().nullable(),
    scope: g.string().nullable(),
    file: g.string(),
    patch: g.number(),
  }),
]);

export const commentLocation = g.object({
  source,
  path: g.string(),
  revision: g.string(),
  line: g.number(),
  side: g.union([g.literal("old"), g.literal("new")]),
  hunk: g.number().optional(),
});
export type CommentLocation = Infer<typeof commentLocation>;

export const lineCommentAnchor = g.object({
  lineText: g.string(),
  location: commentLocation.optional(),
  recipient: g.string().nullable().optional(),
});
export type LineCommentAnchor = Infer<typeof lineCommentAnchor>;

export function commentSource({ path, line, side }: CommentLocation) {
  return `${path}:${line}${side === "old" ? " (before)" : ""}`;
}

export function sameCommentLocation(a: CommentLocation, b: CommentLocation) {
  return (
    a.path === b.path &&
    a.revision === b.revision &&
    a.line === b.line &&
    a.side === b.side &&
    a.hunk === b.hunk &&
    sameCommentSource(a.source, b.source)
  );
}

export function sameCommentSource(
  a: CommentLocation["source"],
  b: CommentLocation["source"],
) {
  if (a.kind === "file" && b.kind === "file") return a.path === b.path;
  if (a.kind === "diff" && b.kind === "diff")
    return a.path === b.path && a.toolId === b.toolId;
  return (
    a.kind === "comparison" &&
    b.kind === "comparison" &&
    a.toolId === b.toolId &&
    a.scope === b.scope &&
    a.file === b.file &&
    a.patch === b.patch
  );
}

export class LineCommentSendError extends ChatError {
  constructor(message: string) {
    super("failed", message);
  }
}

/** Ask core to validate the anchors before sending their text. */
export async function revalidateLineComments(
  client: ChatClient,
  chatId: string,
  quotes: Quote[],
  recipient?: string,
) {
  const comments = quotes.flatMap((quote) => (quote.code ? [quote.code] : []));
  if (!comments.length) return recipient;
  try {
    return (
      (await client.validateLineComments(chatId, comments, recipient)) ??
      undefined
    );
  } catch (error) {
    if (error instanceof ChatError)
      throw new LineCommentSendError(error.message);
    throw error;
  }
}
