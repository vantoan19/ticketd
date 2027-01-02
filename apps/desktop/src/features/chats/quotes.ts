import { useCallback, useEffect, useSyncExternalStore } from "react";
import { g, type Infer } from "@/lib/wire-guard";
import type { LinkRef } from "@/features/chats/client";
import { readWorkspaceId } from "@/lib/api/workspace-id";
import { useWorkspaceScope } from "@/lib/workspace-change";
import {
  commentSource,
  lineCommentAnchor,
  LineCommentSendError,
  type CommentLocation,
} from "./comment-anchors";
import {
  pictureCommentAnchor,
  pictureCommentLabel,
  type PictureCommentAnchor,
} from "./picture-comment-anchors";
import {
  selectionCommentAnchor,
  selectionCommentSource,
  type SelectionCommentAnchor,
} from "./selection-comment-anchors";

const persistedComment = g.object({
  id: g.string(),
  source: g.string(),
  text: g.string(),
  record: g.literal(null),
  code: lineCommentAnchor.optional(),
  picture: pictureCommentAnchor.optional(),
  selection: selectionCommentAnchor.optional(),
  pictureRemoved: g.number().int().positive().optional(),
});

/**
 * Text quoted into a Chat with Add to chat: a copy of what was selected, the
 * record it came from (linked when the message is sent) and where in it.
 * Agents still read the record itself through ticketd (spec 21.4).
 */
export type Quote = {
  id: string;
  /** "T-KQ12 · Description", "Login hardening spec". */
  source: string;
  text: string;
  record: LinkRef | null;
  /** The single line explicitly selected when adding a comment. */
  code?: Infer<typeof persistedComment>["code"];
  picture?: PictureCommentAnchor | undefined;
  selection?: SelectionCommentAnchor | undefined;
  pictureRemoved?: number | undefined;
};

export const isComment = (quote: Quote) =>
  Boolean(
    quote.code || quote.picture || quote.selection || quote.pictureRemoved,
  );

/** Where New Chat keeps its quotes, beside each Chat's own. */
export const NEW_CHAT = "new";

const store = new Map<string, Quote[]>();
const recoveryKeys = new Map<string, string>();
const pictureReplacements = new Map<string, string>();
const listeners = new Set<() => void>();
const NONE: Quote[] = [];
const changed = () => listeners.forEach((listener) => listener());

/** Adds a quote to a Chat's composer, shown there whenever it is next open. */
export function addQuote(chatId: string, quote: Omit<Quote, "id">) {
  store.set(chatId, [
    ...(store.get(chatId) ?? NONE),
    { ...quote, id: crypto.randomUUID() },
  ]);
  changed();
}

export function quoteDraft(chatId: string) {
  return store.get(chatId) ?? NONE;
}

export function requireCurrentCommentDraft(
  chatId: string,
  submitted: Quote[],
  recipientUnchanged: boolean,
) {
  const current = quoteDraft(chatId);
  if (submitted.some((quote) => isComment(quote) && !current.includes(quote)))
    throw new LineCommentSendError(
      "Your comments changed during verification. Send the draft again.",
    );
  if (!recipientUnchanged && submitted.some(isComment))
    throw new LineCommentSendError(
      "The recipient changed during comment verification. Check the recipient and send the draft again.",
    );
}

export function clearQuoteDrafts() {
  recoveryKeys.clear();
  pictureReplacements.clear();
  if (!store.size) return;
  store.clear();
  changed();
}

export function clearQuotes(chatId: string, sent?: Quote[]) {
  const current = store.get(chatId);
  if (!current) return;
  const left = sent ? current.filter((quote) => !sent.includes(quote)) : [];
  if (left.length === current.length) return;
  if (current.some((quote) => isComment(quote) && !left.includes(quote))) {
    try {
      saveComments(chatId, left);
    } catch {
      // The message has already been accepted. A storage failure must not retry it.
    }
  }
  replaceQuotes(chatId, left);
}

function replaceQuotes(chatId: string, quotes: Quote[]) {
  if (quotes.length) store.set(chatId, quotes);
  else store.delete(chatId);
  changed();
}

function saveComments(chatId: string, quotes: Quote[]) {
  const key = recoveryKeys.get(chatId);
  if (!key) return;
  const comments = quotes.filter(isComment);
  if (comments.length) localStorage.setItem(key, JSON.stringify(comments));
  else localStorage.removeItem(key);
}

function recoverCommentsFor(chatId: string, workspace: string) {
  const key = `ticketd.chat.line-comments:${JSON.stringify([workspace, chatId])}`;
  if (recoveryKeys.get(chatId) === key) return;
  recoveryKeys.set(chatId, key);
  const textQuotes = quoteDraft(chatId).filter((quote) => !isComment(quote));
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    const recovered = g.array(persistedComment).safeParse(raw);
    if (recovered.success && recovered.data.length) {
      replaceQuotes(chatId, [
        ...textQuotes,
        ...recovered.data.filter(isComment),
      ]);
      return;
    }
  } catch {
    // A missing or unreadable recovery slot cannot provide a draft.
  }
  if (textQuotes.length !== quoteDraft(chatId).length)
    replaceQuotes(chatId, textQuotes);
  else changed();
}

function setComment(chatId: string, quote: Quote) {
  if (!recoveryKeys.has(chatId))
    throw new Error("The Workspace is still opening.");
  const current = quoteDraft(chatId);
  const next = current.some((item) => item.id === quote.id)
    ? current.map((item) => (item.id === quote.id ? quote : item))
    : [...current, quote];
  saveComments(chatId, next);
  replaceQuotes(chatId, next);
}

/** A Chat's quotes, with the means to remove one. */
export function useQuotes(chatId: string, recoverComments = false) {
  const workspace = useWorkspaceScope();
  useEffect(() => {
    if (!chatId || !recoverComments || recoveryKeys.has(chatId)) return;
    let active = true;
    void readWorkspaceId().then(
      (id) => {
        if (active) recoverCommentsFor(chatId, id);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [chatId, recoverComments, workspace]);
  const quotes = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => quoteDraft(chatId),
  );
  const replacementId = useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => pictureReplacements.get(chatId),
  );
  const replacePicture = useCallback(
    (id?: string) => {
      if (id) pictureReplacements.set(chatId, id);
      else pictureReplacements.delete(chatId);
      changed();
    },
    [chatId],
  );
  const remove = useCallback(
    (id: string) => {
      const current = quoteDraft(chatId);
      const next = current.filter((quote) => quote.id !== id);
      if (current.some((quote) => quote.id === id && isComment(quote)))
        saveComments(chatId, next);
      replaceQuotes(chatId, next);
    },
    [chatId],
  );
  const addComment = useCallback(
    (
      location: CommentLocation,
      recipient: string | null,
      lineText: string,
      text: string,
    ) => {
      setComment(chatId, {
        id: crypto.randomUUID(),
        record: null,
        source: commentSource(location),
        text,
        code: { lineText, location, recipient },
      });
    },
    [chatId],
  );
  const editComment = useCallback(
    (id: string, text: string) => {
      const comment = quoteDraft(chatId).find((quote) => quote.id === id);
      if (comment && isComment(comment))
        setComment(chatId, { ...comment, text });
    },
    [chatId],
  );
  const addSelectionComment = useCallback(
    (selection: SelectionCommentAnchor, text: string) => {
      setComment(chatId, {
        id: crypto.randomUUID(),
        record: null,
        source: selectionCommentSource(selection),
        text,
        selection,
      });
    },
    [chatId],
  );
  const addPictureComment = useCallback(
    (
      anchor: Omit<PictureCommentAnchor, "number">,
      text: string,
      replace?: string,
    ) => {
      const previous = quoteDraft(chatId).find((quote) => quote.id === replace);
      const number =
        previous?.picture?.number ??
        Math.max(
          0,
          ...quoteDraft(chatId).map(
            (quote) => quote.picture?.number ?? quote.pictureRemoved ?? 0,
          ),
        ) + 1;
      const picture = { ...anchor, number };
      setComment(chatId, {
        id: previous?.id ?? crypto.randomUUID(),
        record: null,
        source: pictureCommentLabel(picture),
        text,
        picture,
      });
    },
    [chatId],
  );
  const removePicture = useCallback(
    (id: string) => {
      const comment = quoteDraft(chatId).find((quote) => quote.id === id);
      if (comment?.picture)
        setComment(chatId, {
          ...comment,
          picture: undefined,
          pictureRemoved: comment.picture.number,
        });
    },
    [chatId],
  );
  return {
    quotes,
    remove,
    addComment,
    editComment,
    addSelectionComment,
    addPictureComment,
    removePicture,
    replacePicture,
    replacement: quotes.find(
      (quote) => quote.id === replacementId && quote.picture,
    ),
  };
}

/** The message the harness receives: each quote as a Markdown block quote, then the text. */
export function quotedMessage(quotes: Quote[], text: string) {
  const blocks = quotes.map((quote) =>
    [
      `> From ${quote.source}:`,
      ...(quote.code
        ? [`> Line text: ${quote.code.lineText}`, ">", "> Comment:"]
        : []),
      ...(quote.selection?.excerpt
        ? [
            "> Selection:",
            ...quote.selection.excerpt.split("\n").map((line) => `> ${line}`),
            ">",
            "> Comment:",
          ]
        : []),
      ...(quote.picture
        ? [
            `> Attached: Picture comment ${quote.picture.number}.png`,
            ">",
            "> Comment:",
          ]
        : []),
      ...quote.text.split("\n").map((line) => `> ${line}`),
    ]
      .join("\n")
      .replace(/> $/gm, ">"),
  );
  return [...blocks, text].filter(Boolean).join("\n\n");
}

/** The records the quotes came from, each once. */
export function quoteLinks(quotes: Quote[]): LinkRef[] {
  const links: LinkRef[] = [];
  for (const { record } of quotes)
    if (
      record &&
      !links.some((link) => link.kind === record.kind && link.id === record.id)
    )
      links.push(record);
  return links;
}

/**
 * Marks rendered text that Add to chat may quote: a Document in Read mode, a
 * ticket description not being edited, an update. Spread on its container.
 * `origin` names what Create ticket from selection links back to: the
 * source's Markdown link target (`T-KQ12` as `ticketd://ticket/T-KQ12`) and
 * the project the new ticket starts in.
 */
export const chatSource = (
  source: string,
  record: LinkRef | null,
  origin?: {
    link?: string;
    project?: string | null;
    /** An update's agent author ("" for the person's own) and when it was reported. */
    update?: { author: string; at: string };
  },
) => ({
  "data-chat-source": source,
  ...(record && { "data-chat-record": `${record.kind}:${record.id}` }),
  ...(origin?.link && { "data-chat-link": origin.link }),
  ...(origin?.project && { "data-chat-project": origin.project }),
  ...(origin?.update && {
    ...(origin.update.author && {
      "data-chat-update-author": origin.update.author,
    }),
    "data-chat-update-at": origin.update.at,
  }),
});
