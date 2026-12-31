/**
 * The field at the bottom of the canvas: what waits, who answers and Send. Words
 * typed here without a pin come with a later step.
 */
import { useState } from "react";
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
import type { DesignWaiting } from "@/lib/api/design-waiting";
import { sendingWords } from "./part";
import { toSend, type Send } from "./use-send";

export function CommentField({
  inChat,
  waiting,
  send,
  removed,
  onSend,
  onOpen,
  onDelete,
  onUndo,
}: {
  /** The comments wait in the Chat's box, so there is no second field here. */
  inChat: boolean;
  waiting: DesignWaiting[];
  send: Send;
  /** A comment was just deleted and can come back. */
  removed: boolean;
  onSend: () => void;
  onOpen: (waiting: DesignWaiting) => void;
  onDelete: (waiting: DesignWaiting) => void;
  onUndo: () => void;
}) {
  const [listed, setListed] = useState(false);
  const count = toSend(waiting).length;
  const onTheWay = waiting.find((each) => each.sending)?.sending;
  if (inChat ? !removed : !waiting.length && !removed) return null;
  return (
    <div className="design-field" data-float="" data-box-part="">
      {removed && (
        <p role="status" className="design-field-line">
          Deleted a comment.
          <Button type="button" variant="ghost" size="control" onClick={onUndo}>
            Undo
          </Button>
        </p>
      )}
      {!inChat && onTheWay && (
        <p role="status" className="design-field-line">
          {sendingWords(onTheWay)}
        </p>
      )}
      {!inChat && send.failed && (
        <p role="alert" className="design-field-line">
          Not sent. Your comments still wait.
        </p>
      )}
      {listed && (
        <ul className="design-tray" aria-label="Waiting comments">
          {waiting.map((each) => (
            <li key={each.discussion_id}>
              <DesktopIcon name="MessageSquare" size={14} />
              <button type="button" onClick={() => onOpen(each)}>
                {each.words}{" "}
                <span>
                  {each.locator.kind === "design" && each.locator.words}
                  {each.note && " · note"}
                  {each.sending && " · on its way"}
                </span>
              </button>
              {!each.sending && (
                <IconButton
                  label="Delete comment"
                  size="icon-compact"
                  onClick={() => onDelete(each)}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              )}
            </li>
          ))}
        </ul>
      )}
      {!inChat && waiting.length > 0 && (
        <div
          className="design-field-row"
          onKeyDown={(event) => {
            if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey))
              return;
            event.preventDefault();
            onSend();
          }}
        >
          <Select
            value={send.chosen ?? ""}
            disabled={!send.recipients.length}
            onValueChange={send.choose}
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
            </SelectContent>
          </Select>
          <Button
            type="button"
            variant="ghost"
            size="control"
            aria-expanded={listed}
            onClick={() => setListed(!listed)}
          >
            <DesktopIcon name="MessageSquare" />
            {waiting.length === 1 ? "1 comment" : `${waiting.length} comments`}
          </Button>
          <Button
            type="button"
            size="control"
            data-field-send=""
            disabled={!count || !send.chosen || send.busy}
            onClick={onSend}
          >
            {count > 1 ? `Send ${count}` : "Send"}
          </Button>
        </div>
      )}
    </div>
  );
}
