/** Start or Working, beside a ticket's assigned Agent. */
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import { useChatRequests } from "@/features/chats/chat-contexts";
import type { Ticket } from "@/lib/api/client";
import {
  useStartAgent,
  useStarting,
  useWorkingChat,
  type StartedAgent,
} from "./agent-start";
import { agentTarget, openAgentChat } from "./ticket-agent-state";

/** Beside the assigned Agent: Start, or Working, which opens its Chat. */
export function AgentStart({
  ticket,
  agent,
  rail,
}: {
  ticket: Pick<Ticket, "id" | "reference" | "place">;
  agent: StartedAgent;
  rail: boolean;
}) {
  const { reference } = ticket;
  const start = useStartAgent();
  const { requestChat } = useChatRequests();
  const working = useWorkingChat(ticket.id, agent.id);
  const pending = useStarting(reference, agent.id);
  const running = pending || !!working;
  // The narrow line has no room to offer a start, only to say what runs.
  if (!rail && !running) return null;
  return (
    <Button
      variant={running ? "ghost" : "outline"}
      size="compact"
      aria-label={
        running
          ? `Open ${agent.name}’s Chat`
          : `Start ${agent.name} on ${reference}`
      }
      data-running={running || undefined}
      aria-busy={(!working && pending) || undefined}
      onClick={() => {
        if (working)
          requestChat(openAgentChat(agentTarget(working), reference));
        else void start(reference, agent, ticket.place);
      }}
    >
      {running ? (
        <>
          <Spinner size={12} />
          {working ? "Working" : "Starting…"}
        </>
      ) : (
        <>
          <DesktopIcon name="Play" size="inherit" data-icon="inline-start" />
          Start
        </>
      )}
    </Button>
  );
}
