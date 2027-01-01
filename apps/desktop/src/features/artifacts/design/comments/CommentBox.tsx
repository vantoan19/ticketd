/**
 * The box beside a part while you write: the words, who answers, Add, Send and the
 * bin. It stands in canvas units and keeps its size on the screen, so it costs
 * nothing while you move.
 */
import { useEffect, useRef, type KeyboardEvent, type Ref } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { BoxFoot } from "./BoxFoot";
import { sendingWords } from "./part";
import type { Draft } from "./use-draft";
import type { Send } from "./use-send";

export function CommentBox({
  ref,
  name,
  why,
  draft,
  pulling,
  send,
  waiting,
  existing,
  sending,
  gone,
  old,
  onAdd,
  onSend,
  onDelete,
  onClose,
}: {
  ref: Ref<HTMLDivElement>;
  /** What the part is called, such as "Pay button". */
  name: string;
  /** Why this is asked for in words and not written on the screen. */
  why?: string | undefined;
  draft: Draft;
  /** An edge of the part is being pulled, so the box steps aside. */
  pulling: boolean;
  send: Send;
  /** How many comments a Send would take besides this one. */
  waiting: number;
  /** This comment waited before the box was opened. */
  existing: boolean;
  sending: { unconfirmed: boolean } | null;
  /** The version or File it was about is gone. */
  gone: boolean;
  /** The version on screen became an earlier one. */
  old: boolean;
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
  const { empty } = draft;
  const keys = (event: KeyboardEvent) => {
    // Enter that only ends a composition belongs to the input method.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape") onClose();
    else if (event.key === "Enter" && !event.shiftKey && !locked && !empty) {
      if ((event.metaKey || event.ctrlKey) && !draft.note && !old) onSend();
      else onAdd();
    } else return;
    event.preventDefault();
    event.stopPropagation();
  };
  return (
    <div
      ref={ref}
      role="dialog"
      aria-label={`Comment on ${name}`}
      className="design-box"
      data-float=""
      data-box-part=""
      data-keep-size=""
      data-pulling={pulling || undefined}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        // The recipient menu is a portal. Its Escape belongs to the menu.
        if (!event.currentTarget.contains(event.target as Node)) return;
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
            data-empty={empty || undefined}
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
        <BoxFoot
          send={send}
          note={draft.note}
          old={old}
          empty={empty}
          count={waiting + 1}
          addLabel={existing ? "Done" : "Add"}
          onNote={(note) => draft.change({ note })}
          onAdd={onAdd}
          onSend={onSend}
        />
      )}
    </div>
  );
}
