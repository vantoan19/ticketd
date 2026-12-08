import { useCallback, useSyncExternalStore } from "react";

export type DiffReviewSide = "new" | "old";

/**
 * One inline diff review annotation held in Chat draft state until the person
 * clears the batch or hands it off into the Composer with `Send review`.
 */
export type DiffReviewComment = {
  id: string;
  path: string;
  line: number;
  side: DiffReviewSide;
  lineText: string;
  body: string;
};

const store = new Map<string, DiffReviewComment[]>();
const listeners = new Set<() => void>();
const NONE: DiffReviewComment[] = [];

const changed = () => listeners.forEach((listener) => listener());

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Appends a trimmed inline review annotation for `chatId`. */
export function addReviewComment(
  chatId: string,
  comment: Omit<DiffReviewComment, "id">,
) {
  const body = comment.body.trim();
  if (!body) return;
  store.set(chatId, [
    ...(store.get(chatId) ?? NONE),
    { ...comment, body, id: crypto.randomUUID() },
  ]);
  changed();
}

/** Removes a single pending review annotation from `chatId`. */
export function removeReviewComment(chatId: string, commentId: string) {
  const current = store.get(chatId);
  if (!current) return;
  const next = current.filter((comment) => comment.id !== commentId);
  if (next.length === current.length) return;
  if (next.length > 0) store.set(chatId, next);
  else store.delete(chatId);
  changed();
}

/** Clears all pending review annotations for `chatId`. */
export function clearReviewComments(chatId: string) {
  if (!store.delete(chatId)) return;
  changed();
}

/** Subscribes to the pending diff review annotations for `chatId`. */
export function useDiffReviewComments(
  chatId: string | undefined,
): readonly DiffReviewComment[] {
  const snapshot = useCallback(
    () => (chatId ? (store.get(chatId) ?? NONE) : NONE),
    [chatId],
  );
  return useSyncExternalStore(subscribe, snapshot);
}

/**
 * Formats batched diff comments grouped by file path as readable `file:line`
 * Markdown bullets for the Composer.
 */
export function formatDiffReviewMessage(
  comments: readonly DiffReviewComment[],
): string {
  if (comments.length === 0) return "";
  const grouped = new Map<string, DiffReviewComment[]>();
  for (const comment of comments) {
    const bucket = grouped.get(comment.path);
    if (bucket) bucket.push(comment);
    else grouped.set(comment.path, [comment]);
  }
  const sections: string[] = [];
  for (const [path, items] of grouped) {
    const sorted = [...items].sort((a, b) => a.line - b.line);
    const bullets = sorted.map((item) => {
      const sideLabel = item.side === "old" ? " (removed)" : "";
      const [firstLine = "", ...restLines] = item.body.trim().split(/\r?\n/);
      const head = `- \`${path}:${item.line}\`${sideLabel}: ${firstLine}`;
      if (restLines.length === 0) return head;
      return [head, ...restLines.map((line) => `  ${line}`)].join("\n");
    });
    sections.push(`\`${path}\`\n${bullets.join("\n")}`);
  }
  return `Review comments:\n\n${sections.join("\n\n")}`;
}
