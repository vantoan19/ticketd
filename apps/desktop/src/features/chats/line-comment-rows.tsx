import {
  createContext,
  useCallback,
  useContext,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { MessageSquarePlus } from "@/lib/icons";
import { useChatClient } from "./client";
import { sameCommentLocation, type CommentLocation } from "./comment-anchors";
import { draftOf } from "./drafts";
import { LineCommentForm } from "./LineComment";
import { useQuotes } from "./quotes";

type CommentRow = CommentLocation & { text: string };

function lineLabel({ line, side }: CommentRow) {
  return `Comment on line ${line}${side === "old" ? " (before)" : ""}`;
}

export const LineCommentRecipient = createContext<string | null>(null);

export function useLineCommentRecipient(chatId: string | undefined) {
  const client = useChatClient();
  const answering = useContext(LineCommentRecipient);
  return () =>
    (chatId ? draftOf(client, chatId).snapshot().recipient?.id : null) ??
    answering;
}

export function useLineCommentRows(
  chatId: string | undefined,
  onShowDraft?: (() => void) | undefined,
) {
  const [selected, setSelected] = useState<
    (CommentRow & { recipient: string | null }) | null
  >(null);
  const [text, setText] = useState("");
  const trigger = useRef<HTMLButtonElement | null>(null);
  const selectedInput = useRef<HTMLTextAreaElement | null>(null);
  const focusRequested = useRef(false);
  const shouldFocus = useCallback(() => {
    const requested = focusRequested.current;
    focusRequested.current = false;
    return requested;
  }, []);
  const recipient = useLineCommentRecipient(chatId);
  const { addComment, quotes } = useQuotes(chatId ?? "", Boolean(chatId));
  const isSelected = (row: CommentRow) =>
    selected !== null &&
    selected.text === row.text &&
    sameCommentLocation(selected, row);
  const close = () => {
    setSelected(null);
    setText("");
    trigger.current?.focus({ preventScroll: true });
  };
  if (!chatId) return undefined;
  return {
    detached: (
      revision: (source: CommentLocation["source"]) => string | undefined,
    ) =>
      selected &&
      text &&
      revision(selected.source) !== selected.revision && (
        <div className="diff-comment-draft m-3">
          <p className="diff-comment-draft-head" role="status">
            The original line changed or is unavailable. Copy your unsent
            comment to reuse it.
          </p>
          <textarea
            ref={selectedInput}
            className="diff-comment-draft-input"
            aria-label="Unsent review comment"
            value={text}
            readOnly
          />
          <Button type="button" variant="ghost" size="compact" onClick={close}>
            Discard draft
          </Button>
        </div>
      ),
    action: (row: CommentRow) => (
      <button
        type="button"
        className="diff-line-add line-comment-button"
        aria-label={lineLabel(row)}
        aria-expanded={isSelected(row)}
        onClick={(event) => {
          if (isSelected(row)) trigger.current = event.currentTarget;
          if (text || isSelected(row)) {
            selectedInput.current?.focus({ preventScroll: true });
            return;
          }
          trigger.current = event.currentTarget;
          focusRequested.current = true;
          setSelected({ ...row, recipient: recipient() });
        }}
      >
        <MessageSquarePlus size={12} aria-hidden />
      </button>
    ),
    editor: (row: CommentRow) => {
      const waiting = quotes.filter(
        (quote) =>
          quote.code?.location &&
          sameCommentLocation(quote.code.location, row) &&
          quote.code.lineText === row.text,
      );
      const writing = selected && isSelected(row) && (
        <LineCommentForm
          label={lineLabel(selected)}
          draft={{ text, onChange: setText }}
          inputRef={selectedInput}
          shouldFocus={shouldFocus}
          onCancel={close}
          onSave={(body) => {
            const { text: lineText, recipient, ...location } = selected;
            addComment(location, recipient, lineText, body);
            close();
            onShowDraft?.();
          }}
        />
      );
      if (!waiting.length) return writing;
      return (
        <div className="flex min-w-0 flex-col gap-1 px-3 py-1">
          {waiting.map((quote) => (
            <div key={quote.id} className="diff-comment-draft">
              <div className="diff-comment-draft-footer">
                <span className="wrap-anywhere">{quote.text}</span>
                <span className="text-muted-foreground">
                  In your message box
                </span>
              </div>
            </div>
          ))}
          {writing}
        </div>
      );
    },
  };
}
