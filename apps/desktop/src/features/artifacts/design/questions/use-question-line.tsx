/** The line above the field while a question waits for you. */
import { useContext, type ReactNode } from "react";
import type { DesignQuestion } from "@/lib/api/design-questions";
import { BesideChatContext } from "../comments/beside";
import { CommentsContext } from "../comments/context";
import { FieldLine } from "../comments/FieldLine";
import { keepFocusInField } from "../comments/focus";
import { AskerMark } from "./AskerMark";
import { ReadyAnswers } from "./QuestionAnswers";
import { spokenQuestion } from "./use-questions";

/** The question, with the screen it names leading to its place. */
function linked(
  question: DesignQuestion,
  screen: string | undefined,
  go: () => void,
): ReactNode {
  const at = screen ? question.question.indexOf(screen) : -1;
  // One about the whole Design has no place to go to.
  if (question.pinned?.locator.kind !== "design") return question.question;
  if (!screen || at < 0)
    return (
      <button type="button" className="design-question-link" onClick={go}>
        {question.question}
      </button>
    );
  return (
    <>
      {question.question.slice(0, at)}
      <button type="button" className="ui-record-link" onClick={go}>
        {screen}
      </button>
      {question.question.slice(at + screen.length)}
    </>
  );
}

export function useQuestionLine() {
  const comments = useContext(CommentsContext);
  // Beside a Chat the Chat's own card asks.
  const inChat = !!useContext(BesideChatContext);
  if (!comments?.writable || inChat || comments.send.working) return null;
  const question = spokenQuestion(comments.questions, comments.send.chosen);
  // Its own box is open: it asks there.
  if (!question || comments.open?.thread === question.discussion_id)
    return null;
  const locator = question.pinned?.locator;
  const screen =
    locator?.kind === "design"
      ? comments.design?.screens.find((each) => each.id === locator.screen)
          ?.title
      : undefined;
  return (
    <FieldLine
      mark={<AskerMark name={question.asked_by} />}
      actions={
        <ReadyAnswers
          question={question}
          disabled={comments.send.busy}
          onAnswer={(words) => {
            keepFocusInField();
            void comments.answer(question, words);
          }}
        />
      }
    >
      <span className="sr-only">{question.asked_by} asks: </span>
      {linked(question, screen, () =>
        comments.openPin(question.discussion_id, true),
      )}
    </FieldLine>
  );
}
