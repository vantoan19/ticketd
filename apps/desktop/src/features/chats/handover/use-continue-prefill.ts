import { useEffect, useRef } from "react";
import type { ChatState } from "@/features/chats/client";
import type { ComposerDraft } from "@/features/chats/drafts";
import { useHandoverPick } from "@/features/chats/handover/use-handover";

const CONTINUE = "Continue from where you stopped.";

/**
 * Switching a Chat whose work was cut short starts with the words already written, to
 * send as they are or to change. Words the person has typed stay.
 */
export function useContinuePrefill(chat: ChatState, draft: ComposerDraft) {
  const { pick } = useHandoverPick(chat.id);
  const cutShort =
    Boolean(chat.continue_at) ||
    chat.problem?.kind === "usage_limit" ||
    chat.problem?.kind === "failed";
  // Who goes on is the same: another Agent is asked something of their own.
  const switching = Boolean(
    pick && cutShort && pick.to.agent?.id === pick.from.agent?.id,
  );
  const was = useRef(switching);
  useEffect(() => {
    if (switching && !was.current && !draft.snapshot().text.trim())
      draft.setText(CONTINUE, [], true);
    was.current = switching;
  }, [switching, draft]);
}
