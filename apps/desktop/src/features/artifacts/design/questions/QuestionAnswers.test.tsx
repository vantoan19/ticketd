// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { QuestionAnswers } from "./QuestionAnswers";
import type { DesignQuestion } from "@/lib/api/design-questions";

const question = {
  discussion_id: "d1",
  question: "Which colour?",
  answers: [],
  open: true,
  asked_by: "Claude",
} as unknown as DesignQuestion;

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const field = () => screen.getByLabelText<HTMLTextAreaElement>("Your answer");

const say = (words: string) => {
  fireEvent.change(field(), { target: { value: words } });
  fireEvent.keyDown(field(), { key: "Enter" });
};

test("words of an answer that did not leave are there when the question is shown again", async () => {
  const first = render(
    <QuestionAnswers question={question} onAnswer={async () => false} />,
  );
  say("the darker green");
  await Promise.resolve();
  first.unmount();

  render(<QuestionAnswers question={question} onAnswer={async () => true} />);
  expect(field().value).toBe("the darker green");
});

test("words of an answer that left are gone", async () => {
  const first = render(
    <QuestionAnswers question={question} onAnswer={async () => true} />,
  );
  say("the darker green");
  await Promise.resolve();
  first.unmount();

  render(<QuestionAnswers question={question} onAnswer={async () => true} />);
  expect(field().value).toBe("");
});
