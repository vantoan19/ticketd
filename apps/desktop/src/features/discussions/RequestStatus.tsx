/** Where each question to an Agent stands, and the way into the Chat that answers. */
import { Button } from "@/components/ui/button";
import { useChatFeature } from "@/features/chats/use-chats";
import type { AgentRequest } from "@/lib/api/agent-requests";
import { AdviceNotes } from "./AdviceNotes";

const STATUS: Record<AgentRequest["state"], string | null> = {
  waiting: "Waiting to send",
  working: "Working",
  unconfirmed: "Delivery not confirmed. Check the Chat.",
  unanswered: "No reply. Check the Chat.",
  stopped: "Stopped",
  answered: null,
};

const RUNNING = new Set<AgentRequest["state"]>([
  "waiting",
  "working",
  "unconfirmed",
]);

export function RequestStatus({
  requests,
  reloadKey,
  onStop,
  onLeave,
}: {
  onLeave?: (() => void) | undefined;
  requests: AgentRequest[];
  reloadKey: string;
  onStop: (requestId: string) => void;
}) {
  const { requestChat } = useChatFeature();
  const last = requests.at(-1);
  if (!last) return null;
  return (
    <div className="document-discussion-requests">
      <ul aria-label="Agent requests">
        {requests.map((request) => {
          const status = STATUS[request.state];
          if (!status) return null;
          return (
            <li key={request.id} className="document-discussion-actions">
              <span role="status" className="document-discussion-author">
                {request.agent_name} · {status}
              </span>
              {RUNNING.has(request.state) && (
                <Button
                  type="button"
                  variant="ghost"
                  size="compact"
                  onClick={() => onStop(request.id)}
                >
                  Stop
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      {requests.map((request) => (
        <AdviceNotes
          key={request.id}
          chatId={request.chat_id}
          requestId={request.id}
          reloadKey={`${reloadKey}:${request.state}`}
          resumable={request.resumable}
          onLeave={onLeave}
          unanswered={
            request.state === "unanswered" || request.state === "unconfirmed"
          }
        />
      ))}
      <Button
        type="button"
        variant="link"
        size="inline"
        onClick={() => {
          onLeave?.();
          requestChat({
            kind: "open",
            chatId: last.chat_id,
            retention: "active",
          });
        }}
      >
        Open Chat
      </Button>
    </div>
  );
}
