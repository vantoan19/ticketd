/** What an Agent asked other Agents while it answered, and what to do when one did not reply. */
import { Tooltip } from "@/components/ui/tooltip";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { StatusDot } from "@/components/ui/status-dot";
import { AgentFace } from "@/features/agents/AgentFace";
import { IssueButton, IssueCard } from "@/features/chats/AgentIssueCard";
import {
  useAgentChat,
  useAgentProfile,
} from "@/features/chats/agent-chat-context";
import { useChatFeature } from "@/features/chats/use-chats";
import { adviceClient, type Advice } from "@/lib/api/advice";
import { agentRequests } from "@/lib/api/agent-requests";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import "./agent-chat.css";

const PENDING = new Set<Advice["state"]>(["waiting", "asking"]);
const RETRY = new Set<Advice["state"]>(["timed_out", "failed"]);
/** What the one-line summary says of a single question that has no plain reply. */
const STATE: Partial<Record<Advice["state"], string>> = {
  timed_out: "No reply",
  failed: "Could not answer",
  interrupted: "Interrupted",
  cancelled: "Stopped",
};

function Spinner() {
  return (
    <span className="inline-flex animate-spin">
      <DesktopIcon name="LoaderCircle" size={14} />
    </span>
  );
}

function useAdviceAction(onChange: () => void) {
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const run = (action: Promise<unknown>, what: string) => {
    setFailure(null);
    action.then(onChange, (error: unknown) =>
      setFailure(describeFailure(error, what)),
    );
  };
  return { failure, run };
}

function Face({ advice }: { advice: Advice }) {
  const profile = useAgentProfile({
    id: advice.adviser_id,
    name: advice.adviser_name,
  });
  return <AgentFace agent={profile} size={20} />;
}

function Line({
  agent,
  children,
  onOpen,
}: {
  agent: { id: string; name: string };
  children: string;
  /** Opens the Chat where this was said. */
  onOpen?: (() => void) | undefined;
}) {
  const profile = useAgentProfile(agent);
  return (
    <div className="agent-line">
      <AgentFace agent={profile} />
      <div>
        {onOpen ? (
          <Tooltip content="Open Chat">
            <button type="button" className="agent-line-name" onClick={onOpen}>
              {profile.name}
            </button>
          </Tooltip>
        ) : (
          <strong>{profile.name}</strong>
        )}
        {profile.handle && <small>@{profile.handle}</small>}
        <p>{children}</p>
      </div>
    </div>
  );
}

function useOpenAdvice() {
  const { requestChat } = useChatFeature();
  return (chatId: string) =>
    requestChat({ kind: "open", chatId, retention: "active" });
}

/** One way into the exchange, closed: who was asked, the question and the reply. */
function Exchange({ advice, lead }: { advice: Advice; lead: Lead }) {
  const open = useOpenAdvice();
  return (
    <div className="agent-exchange-log">
      <Line agent={lead}>{advice.question}</Line>
      {advice.answer && (
        <Line
          agent={{ id: advice.adviser_id, name: advice.adviser_name }}
          onOpen={advice.chat_id ? () => open(advice.chat_id ?? "") : undefined}
        >
          {advice.answer}
        </Line>
      )}
      {!advice.answer && advice.chat_id && (
        <Button
          type="button"
          variant="ghost"
          size="control"
          onClick={() => open(advice.chat_id ?? "")}
        >
          Open Chat
        </Button>
      )}
    </div>
  );
}

type Lead = { id: string; name: string };

export function AdviceFold({
  advice,
  lead,
  onChange,
}: {
  advice: Advice[];
  lead: Lead;
  onChange: () => void;
}) {
  const leadName = useAgentProfile(lead).name;
  const { failure, run } = useAdviceAction(onChange);
  const { cutOff } = useAgentChat();
  const [only] = advice;
  if (!only) return null;
  // A reply the cut-off answer never used.
  const state =
    cutOff && only.state === "answered" ? "Saved reply" : STATE[only.state];
  if (advice.length === 1)
    return (
      <details className="agent-exchange">
        <summary>
          <Face advice={only} />
          <span>
            {leadName} asked {only.adviser_name}
          </span>
          {state && <small>{state}</small>}
          {PENDING.has(only.state) && <Spinner />}
          <DesktopIcon name="ChevronDown" size={14} />
        </summary>
        <Exchange advice={only} lead={lead} />
      </details>
    );

  const silent = advice.filter(
    (each) => !PENDING.has(each.state) && each.state !== "answered",
  );
  const working = advice.filter((each) => PENDING.has(each.state));
  const replied = advice.filter((each) => each.state === "answered");
  const counts = [
    silent.length && `${silent.length} no reply`,
    working.length && `${working.length} working`,
    replied.length && `${replied.length} replied`,
  ]
    .filter(Boolean)
    .join(" · ");
  const head = (each: Advice) => (
    <>
      <Face advice={each} />
      <Tooltip content={each.adviser_name} overflowOnly>
        <strong>{each.adviser_name}</strong>
      </Tooltip>
      <Tooltip content={each.question} overflowOnly>
        <span className="agent-asked-question">{each.question}</span>
      </Tooltip>
    </>
  );
  return (
    <details className="agent-exchange" data-many="">
      <summary>
        <strong>
          {leadName} asked {advice.length} Agents
        </strong>
        <small>{counts}</small>
        <DesktopIcon name="ChevronDown" size={14} />
      </summary>
      {[...silent, ...working].map((each) => (
        <div key={each.id} className="agent-asked-row">
          {head(each)}
          {PENDING.has(each.state) ? (
            <Spinner />
          ) : (
            <span className="agent-asked-state">
              <StatusDot tone="attention" />
              {STATE[each.state]}
            </span>
          )}
          {RETRY.has(each.state) && (
            <Button
              type="button"
              variant="outline"
              size="control"
              aria-label={`Ask ${each.adviser_name} again`}
              onClick={() =>
                run(adviceClient.retry(each.id), "ask for advice again")
              }
            >
              Ask again
            </Button>
          )}
        </div>
      ))}
      {replied.length > 0 && (
        <details className="agent-replied">
          <summary>
            <span>Replied</span>
            <small>{replied.length}</small>
            <DesktopIcon name="ChevronRight" size={14} />
          </summary>
          {replied.map((each) => (
            <details key={each.id} className="agent-asked-reply">
              <summary className="agent-asked-row">{head(each)}</summary>
              <Exchange advice={each} lead={lead} />
            </details>
          ))}
        </details>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
    </details>
  );
}

/**
 * The one question a message is waiting on, when it needs the person. Rows of a
 * group carry their own action, so a group has no card.
 */
export function AdviceCard({
  advice,
  lead,
  interrupted,
  quit,
  onChange,
}: {
  advice: Advice[];
  lead: Lead;
  /** The lead's own answer was cut off and waits for the person. */
  interrupted: boolean;
  /** It was cut off because ticketd closed. */
  quit: boolean;
  onChange: () => void;
}) {
  const leadName = useAgentProfile(lead).name;
  const { failure, run } = useAdviceAction(onChange);
  const [only] = advice;
  if (!only || advice.length > 1) return null;
  const retry = RETRY.has(only.state);
  const resume =
    only.state === "interrupted" || (interrupted && only.state === "answered");
  if (!retry && !resume) return null;
  const saved = only.answer !== null;
  return (
    <>
      <IssueCard
        title={
          only.state === "timed_out"
            ? `${only.adviser_name} didn’t reply in time`
            : only.state === "failed"
              ? `${only.adviser_name} couldn’t answer`
              : "Interrupted"
        }
        text={
          retry
            ? `${leadName} carries on without it. Ask again to try once more.`
            : saved
              ? `${leadName} stopped ${quit ? "when ticketd closed" : "before it finished"}. Resume to use the saved reply.`
              : `${leadName} stopped before ${only.adviser_name} replied. Resume to ask again.`
        }
        actions={
          <>
            <IssueButton
              primary
              onClick={() =>
                retry
                  ? run(adviceClient.retry(only.id), "ask for advice again")
                  : run(adviceClient.resume(only.lead_chat_id), "resume")
              }
            >
              {retry ? "Ask again" : saved ? "Resume with reply" : "Resume"}
            </IssueButton>
            {only.discussion_request_id && (
              <IssueButton
                onClick={() =>
                  run(
                    agentRequests.stop(only.discussion_request_id ?? ""),
                    "stop the request",
                  )
                }
              >
                Stop
              </IssueButton>
            )}
          </>
        }
      />
      {failure && <FailureAlert size="compact" failure={failure} />}
    </>
  );
}
