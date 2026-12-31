/** The foot of a box: who answers, Add for the next Send, and Send now. */
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { modifierKeyLabel } from "@/lib/platform";
import type { Send } from "./use-send";

const NOTE = "note";

export function BoxFoot({
  send,
  note,
  empty,
  count,
  addLabel,
  onNote,
  onAdd,
  onSend,
}: {
  send: Send;
  note: boolean;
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
        <Select
          value={note ? NOTE : (send.chosen ?? "")}
          onValueChange={(value) => {
            onNote(value === NOTE);
            if (value !== NOTE) send.choose(value);
          }}
        >
          <SelectTrigger size="sm" variant="ghost" aria-label="Who answers">
            {note && <DesktopIcon name="Note" />}
            <SelectValue placeholder="Who answers" />
          </SelectTrigger>
          <SelectContent data-box-part="">
            {send.recipients.map((each) => (
              <SelectItem key={each.value} value={each.value}>
                {each.label}
              </SelectItem>
            ))}
            <SelectItem value={NOTE}>Only a note</SelectItem>
          </SelectContent>
        </Select>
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
        {!note && (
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
