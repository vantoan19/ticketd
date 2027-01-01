/**
 * The question in the Chat that asked, looking like the Chat's own cards. It is not
 * a harness's question: nothing waits for it, and your own words go in the box.
 */
import { useId } from "react";
import { ButtonKeyHint } from "@/components/ui/button";
import {
  requestChoiceIndex,
  requestModifierHeld,
} from "@/features/chats/dock-focus";
import { WaitingCardHead } from "@/features/chats/WaitingCard";
import type { DesignQuestion } from "@/lib/api/design-questions";
import { agoSentence } from "@/lib/format";

export function ChatQuestionCard({
  question,
  disabled,
  onAnswer,
}: {
  question: DesignQuestion;
  disabled?: boolean;
  onAnswer: (words: string) => void;
}) {
  const title = useId();
  return (
    <div className="chat-activity">
      <div
        role="group"
        tabIndex={-1}
        data-request="question"
        data-wait-card="question"
        aria-labelledby={title}
        onKeyDown={(event) => {
          if (requestModifierHeld(event) || event.shiftKey || event.repeat)
            return;
          const at = requestChoiceIndex(event.key);
          const answer = at === undefined ? undefined : question.answers[at];
          if (!answer || disabled) return;
          event.preventDefault();
          onAnswer(answer);
        }}
      >
        <WaitingCardHead
          title={question.question}
          titleId={title}
          time={`Asked ${agoSentence(question.asked_at)}`}
        />
        <div className="chat-request-body">
          <div className="chat-request-options">
            {question.answers.map((answer, at) => (
              <button
                key={answer}
                type="button"
                className="chat-option"
                disabled={disabled}
                aria-keyshortcuts={String(at + 1)}
                onClick={() => onAnswer(answer)}
              >
                <span>{answer}</span>
                <ButtonKeyHint>{at + 1}</ButtonKeyHint>
              </button>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}
