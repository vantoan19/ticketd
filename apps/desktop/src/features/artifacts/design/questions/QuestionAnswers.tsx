/**
 * A question with its ready answers and your own words, for wherever a design
 * question is read: the box at its pin, the line above the field, a conversation.
 */
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import type { DesignQuestion } from "@/lib/api/design-questions";
import "./questions.css";

export function ReadyAnswers({
  question,
  disabled,
  onAnswer,
}: {
  question: DesignQuestion;
  disabled?: boolean | undefined;
  onAnswer: (words: string) => void;
}) {
  if (!question.open || !question.answers.length) return null;
  return (
    <div className="design-answers" role="group" aria-label="Ready answers">
      {question.answers.map((answer) => (
        <Button
          key={answer}
          type="button"
          variant="edge"
          size="compact"
          disabled={disabled}
          onClick={() => onAnswer(answer)}
        >
          {answer}
        </Button>
      ))}
    </div>
  );
}

/** Your own words always work too. */
export function OwnWords({
  question,
  disabled,
  focus,
  onAnswer,
}: {
  question: DesignQuestion;
  disabled?: boolean | undefined;
  /** Takes the keys when it appears. */
  focus?: boolean;
  /** True once the words are away; else they stay. */
  onAnswer: (words: string) => Promise<boolean>;
}) {
  const [words, setWords] = useState("");
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (focus) field.current?.focus({ preventScroll: true });
  }, [focus]);
  if (!question.open) return null;
  return (
    <textarea
      rows={1}
      ref={field}
      className="design-own-words"
      aria-label="Your answer"
      placeholder={`Or answer ${question.asked_by} in your own words…`}
      value={words}
      onChange={(event) => setWords(event.target.value)}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.keyCode === 229) return;
        if (event.key !== "Enter" || event.shiftKey) return;
        event.preventDefault();
        event.stopPropagation();
        const said = words.trim();
        if (!said || disabled) return;
        void onAnswer(said).then((sent) => sent && setWords(""));
      }}
    />
  );
}

/** The whole of it, for a list of what was said. */
export function QuestionAnswers({
  question,
  disabled,
  onAnswer,
}: {
  question: DesignQuestion;
  disabled?: boolean | undefined;
  onAnswer: (words: string) => Promise<boolean>;
}) {
  return (
    <div className="design-question">
      <p>{question.question}</p>
      <ReadyAnswers
        question={question}
        disabled={disabled}
        onAnswer={(words) => void onAnswer(words)}
      />
      <OwnWords question={question} disabled={disabled} onAnswer={onAnswer} />
    </div>
  );
}
