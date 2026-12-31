import { useEffect, useState } from "react";
import { designRequests, type DesignSentLine } from "@/lib/api/design-requests";
import { useWorkspaceChange } from "@/lib/workspace-change";

/** The lines of a Chat's messages, by message. */
export function useSentDesigns(chatId: string, messages: string) {
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ id: string; lines: DesignSentLine[] }>();
  useEffect(() => {
    let current = true;
    designRequests.sentLines(chatId).then(
      (lines) => current && setRead({ id: chatId, lines }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [chatId, messages, change]);
  return read?.id === chatId ? read.lines : undefined;
}
