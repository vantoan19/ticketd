/** Your unsaved edits, on the line above the field. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { FieldLine } from "../comments/FieldLine";
import { HandContext } from "./context";

export function useHandLine() {
  const hand = useContext(HandContext);
  const line = hand?.line;
  if (!hand || !line) return null;
  if (line.kind === "draft")
    return (
      <FieldLine
        actions={
          <>
            <Button variant="ghost" size="control" onClick={hand.undo}>
              Undo
            </Button>
            <Button
              variant="outline"
              size="control"
              disabled={hand.saving}
              onClick={hand.save}
            >
              Save version
            </Button>
          </>
        }
      >
        {line.words}
      </FieldLine>
    );
  if (line.kind === "stale")
    return (
      <FieldLine
        actions={
          <Button variant="ghost" size="control" onClick={hand.discard}>
            Discard
          </Button>
        }
      >
        Your changes by hand are on{" "}
        {line.number ? `v${line.number}` : "an earlier version"}. A newer
        version was saved.
      </FieldLine>
    );
  return (
    <FieldLine>
      {line.kind === "saved" ? `Saved as v${line.number}.` : line.words}
    </FieldLine>
  );
}
