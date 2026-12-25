/** Attaching a discussion whose passage changed to the words selected now. */
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import type { NewSelection } from "@/lib/api/discussions";

export function MoveDialog({
  open,
  onOpenChange,
  original,
  selection,
  whole,
  onMove,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  original: string;
  selection: NewSelection | null;
  whole: string;
  onMove: (to: NewSelection | null) => Promise<boolean>;
}) {
  const move = async (to: NewSelection | null) => {
    onOpenChange(false);
    await onMove(to);
  };
  return (
    <DialogShell
      open={open}
      onOpenChange={onOpenChange}
      title="Move discussion"
      variant="centered"
      size="sm"
      primaryLabel="Attach here"
      blockedReason={selection ? null : "Select the new text first."}
      onSubmit={() => void move(selection)}
    >
      <dl className="discussion-move">
        <dt>Original</dt>
        <dd>{original}</dd>
        <dt>New location</dt>
        <dd>
          {selection ? (
            selection.quote
          ) : (
            <>
              <p>Nothing selected</p>
              <Button
                type="button"
                variant="ghost"
                size="control"
                className="-ml-2"
                onClick={() => void move(null)}
              >
                Move to whole {whole}
              </Button>
            </>
          )}
        </dd>
      </dl>
    </DialogShell>
  );
}
