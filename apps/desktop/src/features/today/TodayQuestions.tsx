/** The design questions that wait for the person, one row each. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { ArtifactPageNavigation } from "@/features/artifacts/chat/artifact-open";
import { HarnessMark } from "@/features/chats/HarnessMark";
import type { ChatSummary } from "@/features/chats/client";
import type { DesignQuestion } from "@/lib/api/design-questions";

export function TodayQuestions({
  questions,
  chats,
}: {
  questions: readonly DesignQuestion[];
  chats: readonly ChatSummary[];
}) {
  const openArtifact = useContext(ArtifactPageNavigation);
  return questions.map((question) => {
    const chat = chats.find(({ id }) => id === question.chat_id);
    const locator = question.pinned?.locator;
    const open = () =>
      openArtifact?.({
        id: question.artifact_id,
        version: null,
        expanded: true,
        // At its screen; a question about the whole Design opens all of it.
        entry:
          locator?.kind === "design"
            ? {
                kind: "screen",
                id: locator.state ?? locator.screen,
                focus: true,
              }
            : { kind: "all" },
      });
    return (
      <li
        key={question.discussion_id}
        className="today-row-divider"
        data-arrive="row"
      >
        <div className="today-row-main min-h-14">
          {chat ? (
            <HarnessMark
              harness={chat.harness_id ?? ""}
              name={question.asked_by}
              decorative
            />
          ) : (
            <span className="justify-self-center">
              <DesktopIcon name="MessageSquare" size={16} />
            </span>
          )}
          <button
            type="button"
            className="min-w-0 rounded-sm py-2 text-left text-sm focus-visible:ring-2 focus-visible:ring-ring"
            data-today-attention-title
            onClick={open}
          >
            <span className="block font-medium wrap-anywhere">
              {question.question}
            </span>
            <span className="mt-0.5 block text-ui leading-(--text-ui-line) wrap-anywhere text-muted-foreground">
              {question.asked_by} asks · {question.title}
            </span>
          </button>
          <Button
            type="button"
            variant="outline"
            size="compact"
            className="min-w-18"
            aria-label={`Answer ${question.question}`}
            onClick={open}
          >
            Answer
          </Button>
        </div>
      </li>
    );
  });
}
