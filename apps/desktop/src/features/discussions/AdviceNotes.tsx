/** What an Agent's answer drew on: one way into each exchange, and what did not arrive. */
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import { useChatRequests } from "@/features/chats/use-chats";
import { adviceClient, type Advice } from "@/lib/api/advice";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

const STATUS: Partial<Record<Advice["state"], (name: string) => string>> = {
  waiting: (name) => `Asking ${name}`,
  asking: (name) => `Asking ${name}`,
  timed_out: (name) => `No advice from ${name} in time`,
  failed: (name) => `${name} could not answer`,
  interrupted: (name) => `Advice from ${name} was interrupted`,
};

export function AdviceNotes({
  chatId,
  requestId,
  reloadKey,
  unanswered = false,
  resumable = false,
  agents,
  onLeave,
}: {
  /** The saved Agents, for the adviser's face. */
  agents: Agent[];
  onLeave?: (() => void) | undefined;
  /** The discussion's Chat, where the lead asked. */
  chatId: string;
  requestId: string;
  reloadKey: string;
  /** The lead's own answer never came, so it can be resumed with what did. */
  unanswered?: boolean;
  /** The lead's Turn was cut off; resuming sends the question again. */
  resumable?: boolean;
}) {
  const { requestChat } = useChatRequests();
  const [asked, setAsked] = useState<Advice[]>([]);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [version, setVersion] = useState(0);

  useEffect(() => {
    let stale = false;
    adviceClient.asked(chatId).then(
      (list) => {
        if (!stale) setAsked(list);
      },
      (error: unknown) => {
        if (!stale) setFailure(describeFailure(error, "load the advice"));
      },
    );
    return () => {
      stale = true;
    };
  }, [chatId, reloadKey, version]);

  const run = (action: Promise<unknown>, what: string) => {
    setFailure(null);
    action.then(
      () => setVersion((value) => value + 1),
      (error: unknown) => setFailure(describeFailure(error, what)),
    );
  };

  const mine = asked.filter(
    (advice) => advice.discussion_request_id === requestId,
  );
  // One Resume covers the request and its advice.
  const offered = mine.some(
    (advice) =>
      advice.state === "interrupted" ||
      (unanswered && advice.state === "answered"),
  );
  if (!mine.length && !failure && !resumable) return null;
  return (
    <ul aria-label="Advice" className="document-discussion-advice">
      {mine.map((advice) => {
        const status = advice.stop_unconfirmed
          ? `${advice.adviser_name} may still be running`
          : advice.with_next_message
            ? `Advice from ${advice.adviser_name} arrived. It goes with your next message`
            : STATUS[advice.state]?.(advice.adviser_name);
        const open = () => {
          if (!advice.chat_id) return;
          onLeave?.();
          requestChat({
            kind: "open",
            chatId: advice.chat_id,
            retention: "active",
          });
        };
        return (
          <li key={advice.id} className="document-discussion-actions">
            {status && (
              <span role="status" className="document-discussion-author">
                {status}
              </span>
            )}
            {advice.chat_id &&
              (status ? (
                <Button
                  type="button"
                  variant="link"
                  size="inline"
                  onClick={open}
                >
                  Open Chat
                </Button>
              ) : (
                <Button
                  type="button"
                  variant="ghost"
                  size="control"
                  onClick={open}
                >
                  <AgentFace
                    size={18}
                    agent={
                      agents.find(
                        (agent) => agent.id === advice.adviser_id,
                      ) ?? {
                        id: advice.adviser_id,
                        avatar: advice.adviser_name.slice(0, 1),
                      }
                    }
                  />
                  Advice from {advice.adviser_name}
                  <DesktopIcon name="ArrowUpRight" size={12} />
                </Button>
              ))}
            {(advice.state === "timed_out" || advice.state === "failed") && (
              <Button
                type="button"
                variant="ghost"
                size="control"
                onClick={() =>
                  run(adviceClient.retry(advice.id), "ask for advice again")
                }
              >
                Retry
              </Button>
            )}
            {(advice.state === "interrupted" ||
              (unanswered && advice.state === "answered")) && (
              <Button
                type="button"
                variant="ghost"
                size="control"
                onClick={() =>
                  run(adviceClient.resume(advice.lead_chat_id), "resume")
                }
              >
                Resume
              </Button>
            )}
          </li>
        );
      })}
      {resumable && !offered && (
        <li>
          <Button
            type="button"
            variant="ghost"
            size="control"
            onClick={() => run(adviceClient.resume(chatId), "resume")}
          >
            Resume
          </Button>
        </li>
      )}
      {failure && (
        <li>
          <FailureAlert size="compact" failure={failure} />
        </li>
      )}
    </ul>
  );
}
