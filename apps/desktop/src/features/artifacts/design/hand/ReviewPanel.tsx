/** What you and a newer version both changed, one at a time. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import type { DesignChoice, DesignHand } from "@/lib/api/design-hand";
import { useHarnessNamed } from "../changes/use-harness-named";
import { CanvasPanel } from "../canvas/floats";
import { HandContext } from "./context";

/** Who did what to the very words, or else to the screen. */
function says(hand: DesignHand, choice: DesignChoice, by: string) {
  const was = hand.was[choice.id];
  const did =
    !choice.can_yours && !choice.theirs
      ? `removed “${choice.title}”`
      : was
        ? `replaced “${was}”`
        : `changed “${choice.title}”`;
  return `${by} ${did} in v${hand.version_number}. Your other edits still fit.`;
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
  const draft = hand?.draft;
  const maker = useHarnessNamed(draft?.by);
  if (!hand || !draft || !choice || !hand.reviewing) return null;
  const by = maker?.name ?? draft.by ?? "You";
  const count = hand.choices.length;
  return (
    <CanvasPanel
      title={
        count === 1 ? "One edit needs review" : `${count} edits need review`
      }
      onClose={() => hand.review(false)}
    >
      <p className="design-review-words">{says(draft, choice, by)}</p>
      <dl className="design-diff">
        <dt>Your draft</dt>
        <dd>{choice.yours || "Removed"}</dd>
        {choice.theirs && (
          <>
            <dt>
              {draft.buttons.includes(choice.id)
                ? "Current button"
                : (CURRENT[choice.subject] ?? "Current")}
            </dt>
            <dd>{choice.theirs}</dd>
          </>
        )}
      </dl>
      <div className="design-choose">
        {choice.can_yours ? (
          <>
            <Button
              variant="outline"
              size="compact"
              onClick={() => hand.decide(choice.id, "theirs")}
            >
              Keep current
            </Button>
            <Button
              size="compact"
              onClick={() => hand.decide(choice.id, "yours")}
            >
              {choice.subject === "text" ? "Use my text" : "Use mine"}
            </Button>
          </>
        ) : (
          <>
            <Button
              variant="outline"
              size="compact"
              onClick={() => hand.decide(choice.id, "theirs")}
            >
              Discard my change
            </Button>
            {onComment && (
              <Button
                size="compact"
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
