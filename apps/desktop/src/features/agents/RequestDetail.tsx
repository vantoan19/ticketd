import { useContext, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import type { AgentItem } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import type { OpenAgents } from "@/features/agents/route";
import { useDeliberatePress } from "@/features/agents/use-deliberate-press";
import { useOpenItem } from "@/features/agents/use-open-item";
import {
  ChatError,
  useChatClient,
  type TranscriptItem,
} from "@/features/chats/client";
import { draftOf } from "@/features/chats/drafts";
import { isDenyOption } from "@/features/chats/model";
import {
  REQUEST_CLOSED,
  useRequestAnswer,
} from "@/features/chats/use-request-answer";
import { useChat } from "@/features/chats/use-chats";
import { useOpenSource } from "@/features/discussions/open-source";
import { TicketNavigation } from "@/features/tickets/navigation";
import { compactAgo, formatTime } from "@/lib/format";
import "@/features/agents/requests.css";

/**
 * One request where it stands: what was asked and what the Agent waits for. It
 * is answered in the Chat; a long list also answers a plain approval here.
 */
export function RequestDetail({
  agent,
  item,
  busy,
  go,
  arrived,
  onAnswered,
  onBack,
}: {
  agent: Agent;
  item: AgentItem;
  busy: boolean;
  go: OpenAgents;
  /** The page opened this one after an answer, so it takes the focus. */
  arrived: boolean;
  onAnswered: (choice: string) => void;
  onBack: () => void;
}) {
  const { snapshot, error, retry } = useChat(item.chatId);
  const openItem = useOpenItem(go);
  const source = useOpenSource(useContext(TicketNavigation));
  // Newest first: the last message and what still waits are what matter.
  const items = [...(snapshot?.items ?? [])].reverse();
  const asked = items.find((entry) => entry.kind === "user");
  // The oldest still waiting, as the Chat shows first.
  const pending =
    item.group === "needs"
      ? snapshot?.items.find(
          (entry): entry is PendingRequest =>
            entry.kind === "request" && entry.state === "pending",
        )
      : undefined;
  const approval =
    busy && pending && answerableHere(pending) ? pending : undefined;
  // A later approval here stands where the first one's buttons were pressed.
  const [firstApproval, setFirstApproval] = useState(approval?.id);
  if (approval && !firstApproval) setFirstApproval(approval.id);
  // A reply in a Chat on another Agent's question answers that one.
  const reply = item.shared
    ? undefined
    : items.find((entry) => entry.kind === "response");
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (arrived) heading.current?.focus();
  }, [arrived]);
  const asker =
    item.work &&
    source.canOpen(item.work.source.kind, item.work.ticket_reference)
      ? item.work
      : null;
  const openAsker = (work: NonNullable<typeof asker>) =>
    source.open(work.source, work.request.discussion_id, work.ticket_reference);
  const answeredIn = item.group !== "needs" ? asker : null;
  const quote = item.work?.passage ?? item.work?.title;
  const question = item.work?.question ?? asked?.text;
  const askedAt = item.work?.asked_at ?? asked?.at;

  return (
    <section
      className="agent-page agent-request-detail"
      aria-label={item.title}
    >
      <header className="agent-bar">
        <span className="agent-request-back">
          <IconButton label="Back to requests" onClick={onBack}>
            <DesktopIcon name="ArrowLeft" />
          </IconButton>
        </span>
        <Button
          variant="ghost-foreground"
          size="control"
          onClick={() => go({ page: "overview", agentId: agent.id })}
        >
          <AgentFace agent={agent} size={20} />
          <strong className="agent-request-who">{agent.name}</strong>
          <span className="agent-request-handle">@{agent.handle}</span>
        </Button>
        <div className="agent-bar-actions">
          <Button
            variant="ghost-foreground"
            size="control"
            onClick={() => openItem(item)}
          >
            <DesktopIcon name="MessageCircle" data-icon="inline-start" />
            {busy ? "Open Chat" : "Chat"}
          </Button>
        </div>
      </header>
      <div className="agent-request-scroll">
        <div className="agent-request-preview">
          <p className="agent-request-state">
            {item.group === "needs" ? (
              <StatusDot tone="attention" />
            ) : (
              <StatusDot tone="unread" />
            )}
            {approval
              ? `Waiting for you for ${compactAgo(approval.at) ?? "a moment"}`
              : item.state}
          </p>
          {/* Focusable: an answer takes its buttons away. */}
          <h1 ref={heading} tabIndex={-1}>
            {approval ? approval.title : item.title}
          </h1>
          {approval ? (
            <Approval
              key={approval.id}
              chatId={item.chatId}
              chatTitle={item.title}
              request={approval}
              replaced={
                arrived ||
                (firstApproval !== undefined && firstApproval !== approval.id)
              }
              onOpenChat={() => openItem(item)}
              onSent={(choice) => {
                // Nothing moves if the person already went elsewhere.
                if (!heading.current) return;
                heading.current.focus();
                onAnswered(choice);
              }}
            />
          ) : (
            <>
              {quote && (
                <p className="agent-request-quote">
                  <DesktopIcon name="Quote" />
                  {asker ? (
                    <button
                      type="button"
                      className="agent-request-source"
                      aria-label={`Open discussion: ${quote}`}
                      onClick={() => openAsker(asker)}
                    >
                      {quote}
                    </button>
                  ) : (
                    <span>{quote}</span>
                  )}
                </p>
              )}
              {error && (
                <FailureAlert size="compact" failure={error} onRetry={retry} />
              )}
              {question && (
                <div className="agent-request-message">
                  <span className="agent-request-you" aria-hidden="true">
                    <DesktopIcon name="UserRound" />
                  </span>
                  <strong>You</strong>
                  {askedAt && (
                    <time dateTime={askedAt}>
                      {formatTime(new Date(askedAt))}
                    </time>
                  )}
                  <p>{question}</p>
                </div>
              )}
              {!pending && reply && (
                <div className="agent-request-message">
                  <AgentFace agent={agent} />
                  <strong>{agent.name}</strong>
                  <time dateTime={reply.at}>
                    {formatTime(new Date(reply.at))}
                  </time>
                  <p>{reply.text}</p>
                </div>
              )}
              {pending && (
                <section className="agent-request-card">
                  <h2>
                    <DesktopIcon
                      name={
                        pending.request === "approval"
                          ? "ShieldCheck"
                          : "MessageCircleQuestionMark"
                      }
                    />
                    {pending.title}
                  </h2>
                  {(pending.command ?? pending.subject) && (
                    <pre>{pending.command ?? pending.subject}</pre>
                  )}
                  {pending.reason && <p>{pending.reason}</p>}
                </section>
              )}
              <div className="agent-request-go">
                <Button
                  size="control"
                  onClick={() =>
                    answeredIn ? openAsker(answeredIn) : openItem(item)
                  }
                >
                  {answeredIn
                    ? "Open discussion"
                    : item.group === "needs"
                      ? "Review in Chat"
                      : "Continue in Chat"}
                  <DesktopIcon name="ArrowRight" data-icon="inline-end" />
                </Button>
              </div>
            </>
          )}
          {source.viewer}
        </div>
      </div>
    </section>
  );
}

type PendingRequest = Extract<TranscriptItem, { kind: "request" }>;

/** The command lines shown before the rest is asked for. */
const COMMAND_LINES = 5;

/**
 * A plain approval. A question, a ticketd change, a sub-agent's request and
 * choices that carry a note or a warning need the Chat's own view of them.
 */
function answerableHere(request: PendingRequest) {
  return (
    request.request === "approval" &&
    !request.ticketd?.length &&
    !request.owner &&
    request.options.length > 0 &&
    request.options.length <= 3 &&
    !request.options.some((option) => option.warning || option.description)
  );
}

/** What would run and the request's own choices, answered where they stand. */
function Approval({
  chatId,
  chatTitle,
  request,
  replaced,
  onOpenChat,
  onSent,
}: {
  chatId: string;
  chatTitle: string;
  request: PendingRequest;
  /** These buttons stand where answered ones were. */
  replaced: boolean;
  onOpenChat: () => void;
  onSent: (choice: string) => void;
}) {
  const client = useChatClient();
  const [closed, setClosed] = useState(false);
  const [unfolded, setUnfolded] = useState(false);
  const choice = useRef("");
  const { takes, ...press } = useDeliberatePress(replaced);
  const { submit, sending, error } = useRequestAnswer(
    request.id,
    draftOf(client, chatId).questions,
    {
      onAnswer: (answer) =>
        client.answer(chatId, request.id, answer).catch((reason: unknown) => {
          if (!(reason instanceof ChatError) || reason.code !== "stale")
            throw reason;
          setClosed(true);
          return false as const;
        }),
      onSent: (origin, settle) => {
        settle();
        if (
          document.activeElement === origin ||
          document.activeElement === document.body
        )
          onSent(choice.current);
      },
    },
  );
  const command = request.command || request.subject;
  const lines = command?.split("\n") ?? [];
  const more = lines.length - COMMAND_LINES;
  const primary = request.options.find((option) => !isDenyOption(option));
  const failure = error?.failure ?? (closed ? REQUEST_CLOSED : null);
  return (
    <>
      <p className="agent-request-from">
        In{" "}
        <button
          type="button"
          className="agent-request-chat"
          onClick={onOpenChat}
        >
          {chatTitle}
        </button>
        .{request.reason && ` ${request.reason}`}
      </p>
      {request.command &&
        request.subject &&
        request.subject !== request.command && (
          <p className="agent-request-from">{request.subject}</p>
        )}
      {command && (
        <div className="agent-request-command">
          <pre>
            {(unfolded ? lines : lines.slice(0, COMMAND_LINES)).join("\n")}
          </pre>
          {more > 0 && (
            <Button
              variant="ghost-foreground"
              size="control"
              aria-expanded={unfolded}
              onClick={() => setUnfolded(!unfolded)}
            >
              {unfolded
                ? "Show less"
                : `Show ${more} more ${more === 1 ? "line" : "lines"}`}
            </Button>
          )}
        </div>
      )}
      {request.folder && (
        <p className="agent-request-from">
          Working folder <code>{request.folder}</code>
        </p>
      )}
      {failure && <FailureAlert size="compact" failure={failure} />}
      <div className="agent-request-choices">
        {request.options.map((option) => (
          <Button
            key={option.id}
            variant={option === primary ? "default" : "edge"}
            size="sm"
            busy={sending !== null}
            {...press}
            onClick={(event) => {
              if (!takes(event)) return;
              choice.current = option.label;
              submit({ option_id: option.id });
            }}
          >
            {option.label}
          </Button>
        ))}
      </div>
    </>
  );
}
