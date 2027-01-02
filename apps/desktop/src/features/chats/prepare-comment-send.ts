import type { ChatClient } from "./client";
import type { ChatAttachmentInput } from "./composer-attachments";
import {
  LineCommentSendError,
  revalidateLineComments,
} from "./comment-anchors";
import { preparePictureComments } from "./picture-comment-anchors";
import { revalidateSelectionComments } from "./selection-comment-anchors";
import type { Quote } from "./quotes";

export async function prepareCommentSend(
  client: ChatClient,
  chatId: string,
  quotes: Quote[],
  action: "send" | "queue",
  recipient?: string,
  attachments?: ChatAttachmentInput[],
) {
  const hasPictures = quotes.some((quote) => quote.picture);
  const hasSelections = quotes.some((quote) => quote.selection);
  if (action === "queue" && hasPictures)
    throw new LineCommentSendError(
      "Send the draft to share its picture comments.",
    );
  const verifiedRecipient = quotes.some((quote) => quote.code)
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
  if (!hasPictures) return { attachments, verifiedRecipient };
  const pictures = await preparePictureComments(
    client,
    chatId,
    quotes,
    verifiedRecipient,
  );
  return {
    attachments: [...(attachments ?? []), ...pictures],
    verifiedRecipient,
  };
}
