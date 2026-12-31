/** Who answers, and the one Send that takes every waiting comment along. */
import { useContext, useRef, useState } from "react";
import { useAgents } from "@/features/discussions/use-agents";
import { designRequests } from "@/lib/api/design-requests";
import type { DesignWaiting } from "@/lib/api/design-waiting";
import { useDesignRequests } from "../../discussion/design-states";
import { BesideChatContext } from "./beside";

const CHAT = "chat:";
const AGENT = "agent:";

export type Recipient = { value: string; label: string };

/** What a Send takes: not notes, and nothing gone or already on its way. */
export const toSend = (waiting: DesignWaiting[]) =>
  waiting.filter((each) => !each.note && !each.gone && !each.sending);

export function useSend(artifactId: string | null, versionId: string) {
  // Nobody is asked where no comments are read.
  const agents = useAgents(!!artifactId);
  const { found } = useDesignRequests(artifactId, !!artifactId);
  const [picked, setPicked] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const maker = found?.maker;
  // Beside a Chat, that Chat is asked unless the person picks another.
  const beside = useContext(BesideChatContext)?.chatId;
  const recipients: Recipient[] = [
    ...(beside ? [{ value: CHAT + beside, label: "This Chat" }] : []),
    ...(maker && maker.chat_id !== beside
      ? [{ value: CHAT + maker.chat_id, label: "The Chat that made it" }]
      : []),
    ...(agents ?? []).map((agent) => ({
      value: AGENT + agent.id,
      label: agent.name,
    })),
  ];
  const chosen = picked ?? recipients[0]?.value ?? null;
  // A retry of the same Send keeps its request, so it is not sent twice.
  const request = useRef<{ key: string; id: string } | null>(null);

  const send = async (ids: string[]) => {
    if (!artifactId || !chosen || !ids.length || busy) return false;
    const key = JSON.stringify([versionId, ids, chosen]);
    if (request.current?.key !== key)
      request.current = { key, id: crypto.randomUUID() };
    setBusy(true);
    try {
      await designRequests.send({
        request_id: request.current.id,
        artifact_id: artifactId,
        version_id: versionId,
        discussion_ids: ids,
        chat_id: chosen.startsWith(CHAT) ? chosen.slice(CHAT.length) : null,
        agent_id: chosen.startsWith(AGENT) ? chosen.slice(AGENT.length) : null,
      });
      request.current = null;
      setFailed(false);
      return true;
    } catch {
      setFailed(true);
      return false;
    } finally {
      setBusy(false);
    }
  };

  return { recipients, chosen, choose: setPicked, send, busy, failed };
}

export type Send = ReturnType<typeof useSend>;
