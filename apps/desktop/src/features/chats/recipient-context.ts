import { createContext, useContext } from "react";
import { canSendQueued, isLive } from "@/features/chats/model";
import type { ChatState } from "@/features/chats/client";

/** The name of the Agent each addressed input was for, by message ID. */
export const AddressedContext = createContext<
  ReadonlyMap<string, { id: string; name: string }>
>(new Map());

/** The Agent a message, or the first addressed message of a turn, was for. */
export function useAskedAgent(...messageIds: string[]) {
  const addressed = useContext(AddressedContext);
  return messageIds
    .map((id) => addressed.get(id))
    .find((agent) => agent !== undefined);
}

/** The Agent the running turn answers; `null` when it answers nobody by name. */
export const TurnRecipientContext = createContext<string | null | undefined>(
  null,
);

/**
 * Whether a queued message can be sent now. A running turn takes only messages
 * for the Agent it already answers.
 */
export function useCanSendQueued(
  chat: Pick<ChatState, "activity" | "steering"> | undefined,
) {
  const addressed = useContext(AddressedContext);
  const turnRecipient = useContext(TurnRecipientContext);
  return (queued: ChatState["queue"][number]) =>
    !!chat &&
    canSendQueued(chat, queued) &&
    (!isLive(chat) ||
      (addressed.get(queued.id)?.id ?? null) === (turnRecipient ?? null));
}
