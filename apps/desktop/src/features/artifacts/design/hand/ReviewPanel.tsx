/** What you and a newer version both changed, one at a time. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import type { DesignChoice } from "@/lib/api/design-hand";
import { CanvasPanel } from "../canvas/floats";
import { HandContext } from "./context";

function says(choice: DesignChoice, number: number) {
  const what = choice.yours === "Moved" ? "the screen" : "this";
  if (!choice.can_yours && !choice.theirs)
    return `“${choice.title}” lost ${what} you changed in v${number}. Your other edits still fit.`;
  return `“${choice.title}” was changed in v${number} too. Your other edits still fit.`;
}

const CURRENT: Record<string, string> = {
  text: "Current text",
  title: "Current title",
  note: "Current note",
  value: "Current value",
};

export function ReviewPanel({
  onComment,
}: {
  /** Keeps a choice as a comment; absent where nothing can be commented on. */
  onComment?: ((choice: DesignChoice) => Promise<void>) | undefined;
}) {
  const hand = useContext(HandContext);
  const choice = hand?.choices[0];
  if (!hand || !choice || !hand.reviewing) return null;
  const number = hand.number!;
  const count = hand.choices.length;
  return (
    <CanvasPanel
      title={
        count === 1 ? "One edit needs review" : `${count} edits need review`
      }
      onClose={() => hand.review(false)}
    >
      <p className="design-review-words">{says(choice, number)}</p>
      <dl className="design-diff">
        <dt>Your draft</dt>
        <dd>{choice.yours || "Removed"}</dd>
        {choice.theirs && (
          <>
            <dt>{CURRENT[choice.subject] ?? "Current"}</dt>
            <dd>{choice.theirs}</dd>
          </>
        )}
      </dl>
      <div className="design-choose">
        {choice.can_yours ? (
          <>
            <Button
              variant="outline"
              size="sm"
              onClick={() => hand.decide(choice.id, "theirs")}
            >
              Keep current
            </Button>
            <Button size="sm" onClick={() => hand.decide(choice.id, "yours")}>
              {choice.subject === "text" ? "Use my text" : "Use mine"}
            </Button>
          </>
        ) : (
          <>
            <Button
              variant="outline"
              size="sm"
              onClick={() => hand.decide(choice.id, "theirs")}
            >
              Discard my change
            </Button>
            {onComment && (
              <Button
                size="sm"
                onClick={() =>
                  void onComment(choice).then(() =>
                    hand.decide(choice.id, "theirs"),
                  )
                }
              >
                Keep as a comment
              </Button>
            )}
          </>
        )}
      </div>
    </CanvasPanel>
  );
}
