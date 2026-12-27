import { useEffect, useState } from "react";
import type { ChatClient, ChatSharedNotes } from "@/features/chats/client";
import { useWorkspaceChange } from "@/lib/workspace-change";

/** The notes each message of a Chat shared. */
export function useSharedNotes(
  client: ChatClient,
  id: string,
  messages: string,
) {
  const change = useWorkspaceChange();
  const [read, setRead] = useState<{ id: string; shared: ChatSharedNotes[] }>();
  useEffect(() => {
    let current = true;
    client.sharedNotes?.(id).then(
      (shared) => current && setRead({ id, shared }),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [client, id, messages, change]);
  return read?.id === id ? read.shared : undefined;
}
