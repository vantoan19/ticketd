/** Starting the Agent assigned to a ticket, and the Chat it then works in. */
import { useSyncExternalStore } from "react";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient } from "@/features/chats/client";
import { useTicketAgents } from "@/features/chats/use-ticket-agents";
import { describeFailure } from "@/lib/api/describe-failure";

export type StartedAgent = { id: string; name: string };

/** Starts on their way, so that the row says so wherever the start was asked. */
const starting = new Set<string>();
/** The request ID of a start that got no answer, repeated by its retry. */
const unanswered = new Map<string, string>();
const listeners = new Set<() => void>();
function announce() {
  for (const listener of listeners) listener();
}
function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Starts the Agent in a Chat of its own. Says what happened on the status line. */
export function useStartAgent() {
  const client = useChatClient();
  const line = useStatusLine();
  return async (reference: string, agent: StartedAgent) => {
    const key = `${reference} ${agent.id}`;
    if (starting.has(key)) return;
    starting.add(key);
    announce();
    const refused = (why: string) =>
      line.show({ message: `Nothing started. ${why}`, tone: "error" });
    try {
      if (!client.startTicketAgent) throw new Error("Chats are not available.");
      const command_id = unanswered.get(key) ?? crypto.randomUUID();
      unanswered.set(key, command_id);
      const { send_error } = await client.startTicketAgent({
        command_id,
        reference,
        agent_id: agent.id,
      });
      unanswered.delete(key);
      if (send_error) refused(send_error);
      else line.show({ message: `${agent.name} started on ${reference}` });
    } catch (reason) {
      refused(
        describeFailure(reason, `start ${agent.name}`, { readable: true })
          .sentence,
      );
    } finally {
      starting.delete(key);
      announce();
    }
  };
}

/**
 * The Agent's Chat while its turn runs on this computer, also while it waits for
 * the person.
 */
export function useWorkingChat(ticketId: string, agentId: string | undefined) {
  const agents = useTicketAgents(agentId ? ticketId : null);
  return agents?.find(
    (entry) =>
      entry.started_agent_id === agentId &&
      !entry.sub_agent &&
      !entry.request_after_finish &&
      entry.work?.state !== "interrupted",
  );
}

/** Whether this start is on its way. */
export function useStarting(reference: string, agentId: string) {
  return useSyncExternalStore(subscribe, () =>
    starting.has(`${reference} ${agentId}`),
  );
}
