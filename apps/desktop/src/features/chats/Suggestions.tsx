import { useEffect, useState } from "react";
import { Inbox } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { Item } from "@/components/ui/item";
import { Reference } from "@/components/ui/reference";
import { WaitingGate } from "@/components/ui/waiting";
import { useChatClient, type Suggestion } from "@/features/chats/client";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import { useWaitingDelay } from "@/lib/waiting";

function Row({
  suggestion,
  onChoose,
}: {
  suggestion: Suggestion;
  onChoose: () => void;
}) {
  return (
    <li>
      <Item asChild>
        <button type="button" className="chat-suggestion" onClick={onChoose}>
          {suggestion.kind === "triage" ? (
            <>
              <Inbox size={16} aria-hidden />
              <span>Triage the Inbox ({suggestion.count})</span>
            </>
          ) : (
            <>
              <StatusIcon
                status={suggestion.ticket.status}
                own={suggestion.ticket.project_status}
                decorative
              />
              <span className="chat-suggestion-words">
                {suggestion.kind === "continue" ? "Continue" : "Review"}{" "}
                <Reference>{suggestion.ticket.reference}</Reference>{" "}
                <span className="chat-suggestion-title">
                  {suggestion.ticket.title}
                </span>
              </span>
            </>
          )}
        </button>
      </Item>
    </li>
  );
}

/**
 * Up to three things to start from, chosen by the host from local records for the
 * chosen folder. Choosing one never sends: New Chat fills the box and links.
 */
export function Suggestions({
  folder,
  linked,
  onChoose,
  refresh = 0,
  supplied,
}: {
  folder: string | null;
  supplied?: readonly Suggestion[] | undefined;
  /** Rises when New Chat is asked for again: suggestions are asked again. */
  refresh?: number;
  /** Tickets already linked to the New Chat; the host leaves them out. */
  linked: string[];
  onChoose: (suggestion: Suggestion) => void;
}) {
  const client = useChatClient();
  const [loaded, setFound] = useState<Suggestion[] | null>(null);
  const found = supplied ?? loaded;
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const key = linked.join(" ");
  const request = `${attempt + refresh} ${folder ?? ""} ${key}`;
  const slow = useWaitingDelay(!found && !failed, request);
  useEffect(() => {
    if (supplied) return;
    let current = true;
    client.suggestions(folder, key ? key.split(" ") : []).then(
      (list) => {
        if (!current) return;
        setFound(list);
        setFailed(false);
      },
      () => {
        if (!current) return;
        setFound(null);
        setFailed(true);
      },
    );
    return () => {
      current = false;
    };
  }, [client, folder, key, request, supplied]);
  if (failed && !supplied)
    return (
      <p className="chat-fine chat-suggestions-failed">
        Couldn't load suggestions.{" "}
        <Button
          variant="ghost"
          size="xs"
          onClick={() => setAttempt((count) => count + 1)}
        >
          Try again
        </Button>
      </p>
    );
  if (!found)
    return (
      <WaitingGate when={slow}>
        <div
          className="chat-suggestions"
          role="status"
          aria-label="Loading suggestions"
        >
          <div className="chat-skel chat-suggestion-skel" aria-hidden="true" />
          <div className="chat-skel chat-suggestion-skel" aria-hidden="true" />
        </div>
      </WaitingGate>
    );
  if (found.length === 0) return null;
  return (
    <section className="chat-suggestions" aria-labelledby="chat-suggested">
      <h3 id="chat-suggested" className="chat-fine">
        Suggested
      </h3>
      <ul>
        {found.map((suggestion) => (
          <Row
            key={
              suggestion.kind === "triage"
                ? "triage"
                : `${suggestion.kind}:${suggestion.ticket.id}`
            }
            suggestion={suggestion}
            onChoose={() => onChoose(suggestion)}
          />
        ))}
      </ul>
    </section>
  );
}
