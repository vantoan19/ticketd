import { g, type Infer } from "@/lib/wire-guard";
import { parseLines } from "@/features/attachments/text-lines";
import { ChatError, type ChatClient, type ChatFileDiff } from "./client";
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

function diffLineText(diff: ChatFileDiff, location: CommentLocation) {
  const hunk = diff.hunks[location.hunk ?? -1];
  if (!hunk) return;
  const before = location.side === "old";
  let number = before ? hunk.old_start : hunk.new_start;
  for (const line of hunk.lines) {
    if (line.kind === (before ? "add" : "remove")) continue;
    if (number++ === location.line) return line.text;
  }
}

export class LineCommentSendError extends ChatError {
  constructor(message: string) {
    super("failed", message);
  }
}

/** Verify the saved sources through scoped reads immediately before accepting a message. */
export async function revalidateLineComments(
  client: ChatClient,
  chatId: string,
  quotes: Quote[],
  recipient?: string,
) {
  const comments = quotes.filter((quote) => quote.code);
  if (!comments.length) return recipient;
  const reads = new Map<string, Promise<unknown>>();
  function read<T>(key: unknown, load: () => Promise<T>): Promise<T> {
    const id = JSON.stringify(key);
    const previous = reads.get(id);
    if (previous) return previous as Promise<T>;
    const pending = load();
    reads.set(id, pending);
    return pending;
  }
  const recipientId =
    recipient ?? (await client.agents?.(chatId))?.answering?.id ?? null;
  for (const quote of comments) {
    const location = quote.code?.location;
    if (!location)
      throw new LineCommentSendError(
        "A saved comment has no verifiable source. Reopen its source and add it again, or remove the comment.",
      );
    if (quote.code?.recipient !== recipientId)
      throw new LineCommentSendError(
        `The comment on ${quote.source} is for a different recipient. Switch back to that recipient or remove the comment.`,
      );
    const { source } = location;
    let actual: string | undefined;
    try {
      if (source.kind === "file") {
        const preview = await read(source, () =>
          client.previewLocalFile(chatId, source.path),
        );
        if (preview.revision === location.revision && "text" in preview)
          actual = parseLines(preview.text).lines[location.line - 1];
      } else {
        let diff: ChatFileDiff | undefined;
        if (source.kind === "diff") {
          diff = await read(source, () =>
            client.fileDiff(chatId, source.path, source.toolId ?? undefined),
          );
        } else {
          const comparison = await read(
            [source.kind, source.toolId, source.scope],
            () =>
              client.turnChanges(
                chatId,
                source.toolId,
                source.scope ?? undefined,
              ),
          );
          if ((comparison.selected ?? null) === source.scope)
            diff = comparison.files.find(
              (file) => (file.anchor ?? file.path) === source.file,
            )?.diffs[source.patch];
        }
        if (diff?.revision === location.revision && diff.path === location.path)
          actual = diffLineText(diff, location);
      }
    } catch {
      throw new LineCommentSendError(
        `The source for the comment on ${quote.source} is no longer available. Reopen it to verify the line or remove the comment.`,
      );
    }
    if (actual !== quote.code?.lineText)
      throw new LineCommentSendError(
        `The source for the comment on ${quote.source} changed. Reopen it and add the comment again, or remove the comment.`,
      );
  }
  return recipientId ?? undefined;
}
