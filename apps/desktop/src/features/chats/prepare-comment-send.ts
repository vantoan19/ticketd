import type { ChatClient } from "./client";
import type { ChatAttachmentInput } from "./composer-attachments";
import {
  LineCommentSendError,
  revalidateLineComments,
  type LineCommentAnchor,
} from "./comment-anchors";
import {
  preparePictureComments,
  type PictureCommentAnchor,
} from "./picture-comment-anchors";
import {
  revalidateSelectionComments,
  type SelectionCommentAnchor,
} from "./selection-comment-anchors";
import type { Quote } from "./quotes";

export type CommentSendGuard = {
  action: "send" | "queue" | "continue" | "sub_agent";
  recipient: string | null;
  lines: LineCommentAnchor[];
  selections: Pick<SelectionCommentAnchor, "source" | "recipient">[];
  pictures: Pick<PictureCommentAnchor, "source" | "digest" | "recipient">[];
};

export async function prepareCommentSend(
  client: ChatClient,
  chatId: string,
  quotes: Quote[],
  action: CommentSendGuard["action"],
  recipient?: string,
  attachments?: ChatAttachmentInput[],
) {
  const lines = quotes.flatMap(({ code }) => (code ? [code] : []));
  const selections = quotes.flatMap(({ selection }) =>
    selection
      ? [{ source: selection.source, recipient: selection.recipient }]
      : [],
  );
  const pictures = quotes.flatMap(({ picture }) =>
    picture
      ? [
          {
            source: picture.source,
            digest: picture.digest,
            recipient: picture.recipient,
          },
        ]
      : [],
  );
  const hasPictures = pictures.length > 0;
  const hasSelections = selections.length > 0;
  if ((action === "queue" || action === "sub_agent") && hasPictures)
    throw new LineCommentSendError(
      "Send the draft to share its picture comments.",
    );
  const verifiedRecipient = lines.length
    ? await revalidateLineComments(client, chatId, quotes, recipient)
    : hasPictures || hasSelections
      ? ((await client.validateLineComments(chatId, [], recipient)) ??
        undefined)
      : recipient;
  if (hasSelections)
    await revalidateSelectionComments(
      client,
      chatId,
      quotes,
      verifiedRecipient,
    );
  const commentGuard: CommentSendGuard | undefined =
    lines.length || hasSelections || hasPictures
      ? {
          action,
          recipient: verifiedRecipient ?? null,
          lines,
          selections,
          pictures,
        }
      : undefined;
  if (!hasPictures) return { attachments, verifiedRecipient, commentGuard };
  const cutouts = await preparePictureComments(
    client,
    chatId,
    quotes,
    verifiedRecipient,
  );
  return {
    attachments: [...(attachments ?? []), ...cutouts],
    verifiedRecipient,
    commentGuard,
  };
}
