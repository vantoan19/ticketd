import { useEffect, useState } from "react";
import { agentRequests, type ChatSource } from "@/lib/api/agent-requests";

/** The discussion `chatId` answers on this desktop, or null. Reads only. */
export function useDiscussionSource(chatId: string | null) {
  const [found, setFound] = useState<{
    chatId: string;
    source: ChatSource | null;
  } | null>(null);
  useEffect(() => {
    if (!chatId) return;
    let stale = false;
    agentRequests.chatSource(chatId).then(
      (source) => {
        if (!stale) setFound({ chatId, source });
      },
      // Without it the Chat only lacks its way back.
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [chatId]);
  return found?.chatId === chatId ? found.source : null;
}
