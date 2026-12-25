import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import type { AgentItem } from "@/features/agents/activity";
import { AgentFace } from "@/features/agents/AgentFace";
import type { Agent } from "@/features/agents/client";
import type { OpenAgents } from "@/features/agents/route";
import { useOpenItem } from "@/features/agents/use-open-item";
import type { TranscriptItem } from "@/features/chats/client";
import { useChat } from "@/features/chats/use-chats";
import { formatTime } from "@/lib/format";

/**
 * One request where it stands: what was asked and what the Agent waits for. It is
 * answered in the Chat, so this page only shows it.
 */
export function RequestDetail({
  agent,
  item,
  go,
  onBack,
}: {
  agent: Agent;
  item: AgentItem;
  go: OpenAgents;
  onBack: () => void;
}) {
  const { snapshot, error, retry } = useChat(item.chatId);
  const openItem = useOpenItem(go);
  // Newest first: the last message and what still waits are what matter.
  const items = [...(snapshot?.items ?? [])].reverse();
  const asked = items.find((entry) => entry.kind === "user");
  const pending = items.find(
    (entry): entry is Extract<TranscriptItem, { kind: "request" }> =>
      entry.kind === "request" && entry.state === "pending",
  );
  const reply = items.find((entry) => entry.kind === "response");
  const quote = item.work?.passage ?? item.work?.title;
  const question = item.work?.question ?? asked?.text;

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
          variant="ghost"
          size="compact"
          onClick={() => go({ page: "overview", agentId: agent.id })}
        >
          <AgentFace agent={agent} size={20} />
          {agent.name}
          <span className="agent-handle">@{agent.handle}</span>
        </Button>
        <div className="agent-bar-actions">
          <Button variant="ghost" size="compact" onClick={() => openItem(item)}>
            <DesktopIcon name="MessageCircle" data-icon="inline-start" />
            Open Chat
          </Button>
        </div>
      </header>
      <div className="agent-scroll">
        <div className="agent-column">
          <p className="agent-request-state">
            {item.group === "needs" && <StatusDot tone="attention" />}
            {item.unseen && item.group === "recent" && (
              <StatusDot tone="unread" />
            )}
            {item.state}
          </p>
          <h1>{item.title}</h1>
          {quote && (
            <p className="agent-request-quote">
              <DesktopIcon name="Quote" />
              {quote}
            </p>
          )}
          {error && (
            <FailureAlert size="compact" failure={error} onRetry={retry} />
          )}
          {question && (
            <div className="agent-request-message">
              <span className="agent-row-you" aria-hidden="true">
                <DesktopIcon name="User" />
              </span>
              <strong>You</strong>
              {item.work && (
                <time dateTime={item.work.asked_at}>
                  {formatTime(new Date(item.work.asked_at))}
                </time>
              )}
              <p>{question}</p>
            </div>
          )}
          {pending ? (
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
          ) : (
            reply && (
              <div className="agent-request-message">
                <AgentFace agent={agent} />
                <strong>{agent.name}</strong>
                <p>{reply.text}</p>
              </div>
            )
          )}
          <Button size="compact" onClick={() => openItem(item)}>
            {item.group === "needs" ? "Review in Chat" : "Continue in Chat"}
            <DesktopIcon name="ArrowRight" data-icon="inline-end" />
          </Button>
        </div>
      </div>
    </section>
  );
}
