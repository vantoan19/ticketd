/** The foot of a box: who answers, Add for the next Send, and Send now. */
import { Button } from "@/components/ui/button";
import { modifierKeyLabel } from "@/lib/platform";
import type { Send } from "./use-send";
import { WhoAnswers } from "./WhoAnswers";

export function BoxFoot({
  send,
  note,
  old,
  empty,
  count,
  addLabel,
  onNote,
  onAdd,
  onSend,
}: {
  send: Send;
  note: boolean;
  /** An earlier version: words can still be kept, never sent. */
  old: boolean;
  /** Nothing is written yet. */
  empty: boolean;
  /** How many comments a Send would take. */
  count: number;
  addLabel: "Add" | "Done";
  onNote: (note: boolean) => void;
  onAdd: () => void;
  onSend: () => void;
}) {
  return (
    <>
      {note && (
        <p className="design-box-state">
          Nobody answers. It stays on the design.
        </p>
      )}
      <div className="design-box-foot">
        <WhoAnswers send={send} note={{ checked: note, choose: onNote }} />
        <span />
        <Button
          type="button"
          variant="edge"
          size="compact"
          disabled={empty}
          onClick={onAdd}
        >
          {addLabel} <kbd aria-hidden="true">↵</kbd>
        </Button>
        {!note && !old && (
          <Button
            type="button"
            size="compact"
            disabled={empty || !send.chosen || send.busy}
            onClick={onSend}
          >
            {count > 1 ? `Send ${count}` : "Send"}{" "}
            <kbd aria-hidden="true">{modifierKeyLabel()} ↵</kbd>
          </Button>
        )}
      </div>
    </>
  );
}
