/** What an Agent's discussion Chat asks of the person, as one card in the reading. */
import type { ReactNode } from "react";
import { AgentApprovalCard } from "@/features/chats/AgentApprovalCard";
import {
  CopyDetails,
  IssueButton,
  IssueCard,
  Undelivered,
} from "@/features/chats/AgentIssueCard";
import { isPlainApproval, type PendingRequest } from "@/features/chats/model";
import type { QuestionDrafts } from "@/features/chats/question-drafts";
import type {
  ChatClient,
  ChatState,
  ItemOf,
  RequestAnswer,
  TranscriptItem,
} from "@/features/chats/client";
import "./agent-chat.css";

type Run = (action: Promise<unknown>, what: string) => void;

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
  drafts,
}: {
  chat: ChatState;
  items: readonly TranscriptItem[];
  pending: readonly PendingRequest[];
  /** The Agent that is answering. */
  name: string;
  handle: string | undefined;
  client: ChatClient;
  run: Run;
  /** Resolves `false` when the request had already closed. */
  answer: (requestId: string, response: RequestAnswer) => Promise<void | false>;
  drafts: QuestionDrafts;
}): AgentIssue {
  const [request] = pending;
  // Anything else keeps the dock, which shows all there is to decide on.
  if (pending.length === 1 && request && isPlainApproval(request)) {
    return {
      paused: "Needs approval",
      handles: "approval",
      card: (
        <AgentApprovalCard
          key={request.id}
          request={request}
          title={`${handle ? `@${handle}` : name} needs approval`}
          drafts={drafts}
          onAnswer={(response) => answer(request.id, response)}
        />
      ),
    };
  }
  // The other cards put the dock away, and what waits there with it.
  if (pending.length > 0) return {};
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
  if (
    problem?.kind === "failed" &&
    !(problem.past && chat.activity === "interrupted")
  ) {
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
