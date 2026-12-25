/** What an Agent's discussion Chat asks of the person, as one card in the reading. */
import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IssueButton, IssueCard } from "@/features/chats/AgentIssueCard";
import { DialogShell } from "@/components/ui/dialog-shell";
import { useCopy } from "@/components/ui/use-copy";
import { isDenyOption, type PendingRequest } from "@/features/chats/model";
import type {
  ChatClient,
  ChatState,
  ItemOf,
  RequestAnswer,
  TranscriptItem,
} from "@/features/chats/client";
import "./agent-chat.css";

type Run = (action: Promise<unknown>, what: string) => void;

function CopyDetails({ text }: { text: string }) {
  const { copy, copied } = useCopy();
  return (
    <IssueButton onClick={() => void copy("Details", text)}>
      {copied ? "Copied" : "Copy details"}
    </IssueButton>
  );
}

function Undelivered({
  name,
  text,
  onRetry,
  onDiscard,
}: {
  name: string;
  text: string;
  onRetry: () => void;
  onDiscard: () => void;
}) {
  const [asking, setAsking] = useState(false);
  return (
    <>
      <IssueCard
        title="Request wasn’t delivered"
        text={`${name} didn’t receive the message. You can safely retry.`}
        actions={
          <>
            <IssueButton primary onClick={onRetry}>
              Try again
            </IssueButton>
            <IssueButton onClick={() => setAsking(true)}>Discard</IssueButton>
          </>
        }
      />
      <DialogShell
        open={asking}
        onOpenChange={setAsking}
        title="Discard request?"
        primaryLabel="Discard request"
        blockedReason={null}
        busy={false}
        onSubmit={() => {
          setAsking(false);
          onDiscard();
        }}
      >
        <p className="agent-discard">The Agent never received this message.</p>
        <blockquote className="agent-discard-words">{text}</blockquote>
      </DialogShell>
    </>
  );
}

export type AgentIssue = {
  /** Said where the composer was, while the composer is put away. */
  paused?: string | undefined;
  card?: ReactNode;
  /** The card stands in for the docked request or problem notice. */
  handles?: "approval" | "problem" | undefined;
};

/** The one thing a discussion's Chat needs from the person, if anything. */
export function agentIssue({
  chat,
  items,
  pending,
  name,
  handle,
  client,
  run,
  answer,
}: {
  chat: ChatState;
  items: readonly TranscriptItem[];
  pending: readonly PendingRequest[];
  /** The Agent that is answering. */
  name: string;
  handle: string | undefined;
  client: ChatClient;
  run: Run;
  answer: (requestId: string, response: RequestAnswer) => Promise<unknown>;
}): AgentIssue {
  const [request] = pending;
  if (pending.length === 1 && request?.request === "approval") {
    const options = [...request.options].sort(
      (a, b) => Number(isDenyOption(a)) - Number(isDenyOption(b)),
    );
    return {
      paused: "Needs approval",
      handles: "approval",
      card: (
        <IssueCard
          icon="approval"
          title={`${handle ? `@${handle}` : name} needs approval`}
          text={request.reason}
          actions={options.map((option, index) => (
            <IssueButton
              key={option.id}
              primary={index === 0 && !isDenyOption(option)}
              onClick={() =>
                run(
                  answer(request.id, { option_id: option.id }),
                  "answer the request",
                )
              }
            >
              {option.label}
            </IssueButton>
          ))}
        >
          {request.folder && (
            <div className="agent-issue-folder">
              <DesktopIcon name="Folder" size={16} />
              <span>{request.folder}</span>
            </div>
          )}
          {request.subject && <code>{request.subject}</code>}
        </IssueCard>
      ),
    };
  }
  const problem = chat.problem;
  if (problem?.kind === "uncertain_delivery" && problem.message_id) {
    const settle = (decision: "resend" | "discard", what: string) =>
      run(
        client.resolveUncertain(chat.id, problem.message_id ?? "", decision),
        what,
      );
    return {
      paused: "Delivery unknown",
      handles: "problem",
      card: (
        <IssueCard
          title="Delivery unknown"
          text={`Check whether ${name} got your message before trying again.`}
          actions={
            <>
              <IssueButton
                primary
                onClick={() => settle("resend", "send it again")}
              >
                Send again
              </IssueButton>
              <IssueButton onClick={() => settle("discard", "discard it")}>
                Don’t send
              </IssueButton>
            </>
          }
        />
      ),
    };
  }
  const unsent = [...items]
    .reverse()
    .find(
      (item): item is ItemOf<"user"> =>
        item.kind === "user" && item.delivery === "not_sent",
    );
  if (unsent && chat.queue.some((each) => each.id === unsent.id))
    return {
      paused: "Not delivered",
      handles: "problem",
      card: (
        <Undelivered
          name={name}
          text={unsent.text}
          onRetry={() =>
            run(client.sendQueuedNow(chat.id, unsent.id), "send it again")
          }
          onDiscard={() =>
            run(client.removeQueued(chat.id, unsent.id), "discard it")
          }
        />
      ),
    };
  if (problem?.kind === "failed") {
    return {
      handles: "problem",
      card: (
        <IssueCard
          icon="failed"
          title={`${name} stopped before it finished`}
          text={problem.message}
          actions={
            <>
              <IssueButton
                primary
                onClick={() => run(client.checkAgain(chat.id), "check again")}
              >
                Check again
              </IssueButton>
              {problem.message && <CopyDetails text={problem.message} />}
            </>
          }
        />
      ),
    };
  }
  return {};
}
