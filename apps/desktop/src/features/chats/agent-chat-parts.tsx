/** What a Chat that involves saved Agents shows beyond an ordinary Chat. */
import { useMemo } from "react";
import { AdviceCard, AdviceFold } from "@/features/chats/AdviceFold";
import type { AgentChat, HomeAgent } from "@/features/chats/agent-chat-context";
import type { ChatState, TranscriptItem } from "@/features/chats/client";
import { turnRuns } from "@/features/chats/model";
import type { ChatAgents } from "@/features/chats/recipient";
import {
  useAdvice,
  useAgentRecords,
  useMessageReferences,
} from "@/features/chats/use-agent-records";
import type { Advice } from "@/lib/api/advice";

/**
 * Advice by the answer it belongs under, keyed by the first item of the turn
 * that answered the message it was asked for. A message with nothing after it
 * yet keeps its advice for the end.
 */
function placeAdvice(items: readonly TranscriptItem[], advice: Advice[]) {
  const byMessage = new Map<string, Advice[]>();
  for (const each of advice) {
    const group = byMessage.get(each.lead_message_id);
    if (group) group.push(each);
    else byMessage.set(each.lead_message_id, [each]);
  }
  const byAnswer = new Map<string, Advice[]>();
  let message: string | undefined;
  for (const item of items) {
    if (item.kind === "user") message = item.id;
    if (item.kind === "user" || item.kind === "turn" || !message) continue;
    const found = byMessage.get(message);
    if (found) {
      byAnswer.set(item.id, found);
      byMessage.delete(message);
    }
  }
  return { byMessage, byAnswer };
}

export function useAgentChatParts(
  chat: ChatState,
  items: readonly TranscriptItem[],
  chatAgents: ChatAgents | undefined,
  homeAgent: HomeAgent | undefined,
) {
  const involved = Boolean(
    chatAgents?.answering || chatAgents?.inputs.length || homeAgent,
  );
  const id = involved ? chat.id : null;
  const agents = useAgentRecords(involved);
  const references = useMessageReferences(id, items.length);
  const [advice, reload] = useAdvice(id, items.length);
  const placed = useMemo(
    () => placeAdvice(items, advice ?? []),
    [items, advice],
  );
  // Cut off by something other than the person's own Stop.
  const stopped = [...items]
    .reverse()
    .find((item) => item.kind === "marker")?.reason;
  const cutOff = chat.activity === "interrupted" && stopped !== "stopped";
  // Who the running turn answers, by name.
  const lastInput = [...items].reverse().find((item) => item.kind === "user");
  const running = involved
    ? (chatAgents?.inputs.find((input) => input.message_id === lastInput?.id)
        ?.agent_name ?? chatAgents?.answering?.name)
    : undefined;
  const value = useMemo<AgentChat>(
    () => ({
      agents,
      homeAgent,
      references: new Map(references?.map((each) => [each.message_id, each])),
      adviceByAnswer: placed.byAnswer,
      onAdviceChange: reload,
      cutOff,
    }),
    // `reload` only asks for another read, so an older one does the same.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [agents, homeAgent, references, placed, cutOff],
  );
  const lead = (each: Advice) => ({
    id: each.lead_agent_id,
    name:
      agents?.get(each.lead_agent_id)?.name ??
      chatAgents?.answering?.name ??
      "The Agent",
  });
  // The answer is waiting on the person: advice cut off, or none arrived.
  const answered = (each: Advice) => placed.byMessage.has(each.lead_message_id);
  const paused = advice?.some(
    (each) => cutOff && ["interrupted", "answered"].includes(each.state),
  )
    ? "Interrupted"
    : !turnRuns(chat) &&
        advice?.some((each) => each.state === "timed_out" && answered(each))
      ? "No reply"
      : undefined;
  // What needs the person, and what has no answer to sit under yet.
  const open = [...placed.byAnswer.values(), ...placed.byMessage.values()];
  const trail = open.map((group) => {
    const [first] = group;
    if (!first) return null;
    const waiting =
      placed.byMessage.has(first.lead_message_id) &&
      (group.length > 1 ||
        !["timed_out", "failed", "interrupted"].includes(first.state));
    return (
      <div key={first.lead_message_id} className="agent-advice-open">
        {waiting && (
          <AdviceFold advice={group} lead={lead(first)} onChange={reload} />
        )}
        <AdviceCard
          advice={group}
          lead={lead(first)}
          interrupted={cutOff && first.lead_message_id === lastInput?.id}
          quit={stopped === "quit"}
          onChange={reload}
        />
      </div>
    );
  });
  return {
    value,
    running,
    paused,
    trail: open.length ? <>{trail}</> : undefined,
  };
}
