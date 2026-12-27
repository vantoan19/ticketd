import { useState, useSyncExternalStore } from "react";
import type { RequestAnswer } from "@/features/chats/client";
import type { QuestionDrafts } from "@/features/chats/question-drafts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/** What to say when the host no longer holds the request that was answered. */
export const REQUEST_CLOSED: FailureDescription = {
  code: "failed",
  title: "Couldn't apply your answer",
  sentence: "The request had already closed.",
  action: null,
  details: "",
};

/**
 * Answering one request, wherever it is shown. The answer under way belongs to
 * the request, so a second press in this view or another does nothing.
 */
export function useRequestAnswer(
  requestId: string,
  drafts: QuestionDrafts,
  {
    onAnswer,
    onSent,
    answerInComposer = false,
  }: {
    /** Resolves `false` when the answer was not applied and needs no retry. */
    onAnswer: (answer: RequestAnswer) => Promise<void | false>;
    /** `origin` had focus when the answer was given; `settle` closes the draft. */
    onSent: (origin: Element | null, settle: () => void) => void;
    answerInComposer?: boolean;
  },
) {
  const [error, setError] = useState<{
    failure: FailureDescription;
    answer: RequestAnswer;
  } | null>(null);
  const sending =
    useSyncExternalStore(drafts.subscribe, drafts.snapshot).get(requestId)
      ?.pending ?? null;
  const submit = (answer: RequestAnswer) => {
    if (!drafts.begin(requestId, answer, answerInComposer)) return;
    const origin = document.activeElement;
    setError(null);
    onAnswer(answer).then(
      (result) => {
        if (result === false) drafts.settle(requestId, answer, false);
        else onSent(origin, () => drafts.settle(requestId, answer, true));
      },
      (reason: unknown) => {
        drafts.settle(requestId, answer, false);
        setError({
          failure: describeFailure(reason, "send your answer"),
          answer,
        });
      },
    );
  };
  return { submit, sending, error };
}
