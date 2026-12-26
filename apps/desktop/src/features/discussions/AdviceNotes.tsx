/** What an Agent's answer drew on: one way into each exchange, and what did not arrive. */
import { useEffect, useId, useState } from "react";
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
  expands = false,
  leadName = "",
}: {
  /** The saved Agents, for the adviser's face. */
  agents: Agent[];
  onLeave?: (() => void) | undefined;
  /** Shows the exchange under a "Consulted" line instead of leading to its Chat. */
  expands?: boolean;
  /** Who asked, over the question in the exchange. */
  leadName?: string;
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
        const adviser = agents.find(
          (agent) => agent.id === advice.adviser_id,
        ) ?? {
          id: advice.adviser_id,
          avatar: advice.adviser_name.slice(0, 1),
        };
        if (expands && !status && advice.answer !== null)
          return (
            <Consulted
              key={advice.id}
              advice={advice}
              adviser={adviser}
              leadName={leadName}
              onOpen={advice.chat_id ? open : undefined}
            />
          );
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
                  <AgentFace size={18} agent={adviser} />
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

/** Who was asked for advice; opening it shows the question and the answer. */
function Consulted({
  advice,
  adviser,
  leadName,
  onOpen,
}: {
  advice: Advice;
  adviser: Pick<Agent, "id" | "avatar">;
  leadName: string;
  /** Opens the adviser's own Chat. */
  onOpen: (() => void) | undefined;
}) {
  const [shown, setShown] = useState(false);
  const id = useId();
  return (
    <li>
      <button
        type="button"
        className="discussion-consulted"
        aria-expanded={shown}
        aria-controls={id}
        onClick={() => setShown(!shown)}
      >
        <DesktopIcon name={shown ? "ChevronDown" : "ChevronRight"} size={13} />
        Consulted
        <AgentFace size={18} agent={adviser} />
        {advice.adviser_name}
      </button>
      <div id={id} className="discussion-exchange" hidden={!shown}>
        <strong>
          {leadName} → {advice.adviser_name}
        </strong>
        <p>{advice.question}</p>
        {onOpen ? (
          <button
            type="button"
            aria-label={`Open the Chat with ${advice.adviser_name}`}
            onClick={onOpen}
          >
            {advice.adviser_name}
          </button>
        ) : (
          <strong>{advice.adviser_name}</strong>
        )}
        <p>{advice.answer}</p>
      </div>
    </li>
  );
}
