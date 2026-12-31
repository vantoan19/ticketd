/**
 * The box beside a part: the words, who answers, Add, Send and the bin. It stands in
 * canvas units and keeps its size on the screen, so it costs nothing while you move.
 */
import { useEffect, useRef, type KeyboardEvent } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { Draft } from "./use-draft";
import type { Send } from "./use-send";
import { sendingWords } from "./part";

const NOTE = "note";

/** Which way the box grows from its anchor, so that it stays on the canvas. */
export type BoxSide = {
  /** "under" stands below or above the part, where neither side has room. */
  x: "right" | "left" | "under";
  y: "down" | "up";
};

export function CommentBox({
  inSheet,
  name,
  why,
  draft,
  at,
  side,
  send,
  waiting,
  sending,
  gone,
  onAdd,
  onSend,
  onDelete,
  onClose,
}: {
  inSheet: boolean;
  /** What the part is called, such as "Pay button". */
  name: string;
  /** Why this is asked for in words and not written on the screen. */
  why?: string | undefined;
  draft: Draft;
  at: { x: number; y: number };
  side: BoxSide;
  send: Send;
  /** How many comments a Send would take besides this one. */
  waiting: number;
  sending: { unconfirmed: boolean } | null;
  /** The version or File it was about is gone. */
  gone: boolean;
  onAdd: () => void;
  onSend: () => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const element = field.current;
    element?.focus({ preventScroll: true });
    element?.setSelectionRange(element.value.length, element.value.length);
  }, []);
  const locked = !!sending || gone;
  const empty = !draft.words.trim();
  const count = waiting + 1;
  const keys = (event: KeyboardEvent) => {
    // Enter that only ends a composition belongs to the input method.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") onClose();
    else if (event.key === "Enter" && !event.shiftKey && !locked && !empty) {
      if ((event.metaKey || event.ctrlKey) && !draft.note) onSend();
      else onAdd();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return (
    <div
      role="dialog"
      aria-label={`Comment on ${name}`}
      className="design-box"
      data-float=""
      data-box-part=""
      // A sheet is not on the canvas, so it has no size to keep.
      data-keep-size={inSheet ? undefined : ""}
      data-side-x={side.x}
      data-side-y={side.y}
      style={{ left: at.x, top: at.y }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        onClose();
      }}
    >
      {why && (
        <p role="status" className="design-box-state">
          {why}
        </p>
      )}
      <div className="design-box-text">
        <textarea
          ref={field}
          rows={1}
          aria-label="Comment"
          placeholder="What should change?"
          value={draft.words}
          readOnly={locked}
          onKeyDown={keys}
          onChange={(event) => draft.change({ words: event.target.value })}
        />
        {!sending && (
          <IconButton
            label="Delete comment"
            size="icon-compact"
            onClick={onDelete}
          >
            <DesktopIcon name="Trash2" />
          </IconButton>
        )}
      </div>
      {draft.failed && (
        <p role="alert" className="design-box-state">
          Not saved yet. Keep this box open and try again.
        </p>
      )}
      {send.failed && (
        <p role="alert" className="design-box-state">
          Not sent. Your comments still wait.
        </p>
      )}
      {locked ? (
        <p role="status" className="design-box-state">
          {sending
            ? sendingWords(sending)
            : "This version is gone. Copy the words or delete them."}
        </p>
      ) : (
        <div className="design-box-foot">
          <Select
            value={draft.note ? NOTE : (send.chosen ?? "")}
            onValueChange={(value) => {
              draft.change({ note: value === NOTE });
              if (value !== NOTE) send.choose(value);
            }}
          >
            <SelectTrigger size="sm" aria-label="Who answers">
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
            size="control"
            disabled={empty}
            onClick={onAdd}
          >
            Add
          </Button>
          {!draft.note && (
            <Button
              type="button"
              size="control"
              disabled={empty || !send.chosen || send.busy}
              onClick={onSend}
            >
              {count > 1 ? `Send ${count}` : "Send"}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
