/** Where each question to an Agent stands, and the way into the Chat that answers. */
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import { StatusDot } from "@/components/ui/status-dot";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { useChatList } from "@/features/chats/use-chats";
import type { AgentRequest } from "@/lib/api/agent-requests";

const PROBLEM: Partial<Record<AgentRequest["state"], string>> = {
  unconfirmed: "Delivery not confirmed",
  unanswered: "No reply",
};

export function RequestStatus({
  requests,
  agents,
  onStop,
  onReview,
}: {
  requests: AgentRequest[];
  agents: Agent[];
  onStop: (requestId: string) => void;
  onReview: (chatId: string) => void;
}) {
  const open = requests.filter((request) => request.state !== "answered");
  if (!open.length) return null;
  return (
    <ul className="discussion-requests" aria-label="Agent requests">
      {open.map((request) => {
        const agent = agents.find((item) => item.id === request.agent_id);
        const running =
          request.state === "waiting" || request.state === "working";
        const problem =
          !running && request.resumable
            ? "Interrupted"
            : PROBLEM[request.state];
        const stop = (
          <Button
            type="button"
            variant="ghost"
            size="control"
            onClick={() => onStop(request.id)}
          >
            <DesktopIcon name="Square" size={12} />
            Stop
          </Button>
        );
        return (
          <li key={request.id} data-state={request.state}>
            {running && (
              <Running
                request={request}
                agent={agent}
                stop={stop}
                onReview={onReview}
              />
            )}
            {problem && (
              <>
                <StatusDot tone="blocked" />
                <span role="status">
                  {request.agent_name} · {problem}
                </span>
                <Button
                  type="button"
                  variant="edge"
                  size="control"
                  onClick={() => onReview(request.chat_id)}
                >
                  Review in Chat
                </Button>
                {request.state === "unconfirmed" && stop}
              </>
            )}
            {request.state === "stopped" && (
              <span role="status" className="discussion-muted">
                {request.agent_name} · Stopped
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function Running({
  request,
  agent,
  stop,
  onReview,
}: {
  request: AgentRequest;
  agent: Agent | undefined;
  stop: ReactNode;
  onReview: (chatId: string) => void;
}) {
  const { chats = [] } = useChatList("active", true) ?? {};
  const chat = chats.find((item) => item.id === request.chat_id);
  // The Chat asks for approval or an answer there; here it would look like work.
  const asks = request.state === "working" && chat?.needs_you;
  if (asks || request.paused)
    return (
      <>
        <StatusDot tone="attention" />
        <span role="status">
          {request.agent_name} · {asks ? chat.status.word : "Queue paused"}
        </span>
        <Button
          type="button"
          variant="edge"
          size="control"
          onClick={() => onReview(request.chat_id)}
        >
          Review in Chat
        </Button>
        {stop}
      </>
    );
  return (
    <>
      <AgentFace
        agent={agent ?? { id: request.agent_id, avatar: "" }}
        size={28}
      />
      <span role="status" className="discussion-muted">
        {request.state === "working"
          ? `${request.agent_name} is working`
          : `${request.agent_name} · Waiting to send`}
      </span>
      {agent && <span className="discussion-muted">@{agent.handle}</span>}
      <span className="discussion-muted discussion-turning">
        <Spinner size={16} />
      </span>
      {stop}
    </>
  );
}
