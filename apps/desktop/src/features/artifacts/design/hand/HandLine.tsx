/** Your unsaved edits, on the line above the field. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { FieldLine } from "../comments/FieldLine";
import { HandContext } from "./context";

export function useHandLine() {
  const hand = useContext(HandContext);
  const line = hand?.line;
  if (!hand || !line) return null;
  if (line.kind === "draft") {
    const waiting = hand.choices.length;
    return (
      <FieldLine
        actions={
          <>
            {line.words && (
              <Button variant="ghost" size="control" onClick={hand.undo}>
                Undo
              </Button>
            )}
            {waiting > 0 && !hand.reviewing ? (
              <Button
                variant="outline"
                size="control"
                onClick={() => hand.review(true)}
              >
                Review
              </Button>
            ) : (
              <Button
                variant="outline"
                size="control"
                disabled={hand.saving || waiting > 0}
                onClick={hand.save}
              >
                Save version
              </Button>
            )}
          </>
        }
      >
        {line.words ||
          (waiting === 1
            ? "1 edit needs review"
            : `${waiting} edits need review`)}
      </FieldLine>
    );
  }
  if (line.kind === "unreadable")
    return (
      <FieldLine
        actions={
          <Button variant="outline" size="control" onClick={hand.discard}>
            Discard
          </Button>
        }
      >
        {line.words}
      </FieldLine>
    );
  return (
    <FieldLine>
      {line.kind === "saved" ? `Saved as v${line.number}.` : line.words}
    </FieldLine>
  );
}
