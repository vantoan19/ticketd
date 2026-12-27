/** The discussions of one Artifact whose Agent waits for the person in its Chat. */
import { useEffect, useState } from "react";
import { needsYou } from "@/features/chats/model";
import { useChatFeature, useChatList } from "@/features/chats/use-chats";
import { agentWork, type AgentWork } from "@/lib/api/agent-work";

export function useAsking(
  artifactId: string | null,
  active: boolean,
): ReadonlySet<string> {
  const { revision } = useChatFeature();
  const chats = useChatList("active", active)?.chats;
  const [work, setWork] = useState<AgentWork[]>([]);
  useEffect(() => {
    if (!active) return;
    let current = true;
    // The list reads without it: a failed read only leaves the dot out.
    agentWork.list().then(
      (found) => current && setWork(found),
      () => {},
    );
    return () => {
      current = false;
    };
  }, [active, revision]);
  const waiting = new Set(
    chats?.filter((chat) => needsYou(chat.status)).map((chat) => chat.id),
  );
  return new Set(
    work
      .filter(
        (item) =>
          item.source.kind === "artifact" &&
          item.source.id === artifactId &&
          waiting.has(item.request.chat_id),
      )
      .map((item) => item.request.discussion_id),
  );
}
