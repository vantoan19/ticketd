import { useRef, useState } from "react";
import { Pencil, X } from "@/lib/icons";
import { IconButton } from "@/components/ui/icon-button";
import type { Quote } from "@/features/chats/quotes";
import { LineCommentForm } from "./LineComment";

/**
 * Quotes waiting in the composer: a muted source line, with Remove quote on
 * hover or focus, over two clamped lines beside a rule. No card: the composer
 * stays the only box. A long selection is kept whole and says how long it is.
 */
export function ComposerQuotes({
  quotes,
  onRemove,
  onEditComment,
}: {
  quotes: Quote[];
  onRemove: (id: string) => void;
  onEditComment?: (id: string, text: string) => void;
}) {
  const [editing, setEditing] = useState<string | null>(null);
  const [removeFailure, setRemoveFailure] = useState(false);
  const editButton = useRef<HTMLButtonElement | null>(null);
  function finishEdit() {
    setEditing(null);
    editButton.current?.focus({ preventScroll: true });
  }
  if (quotes.length === 0) return null;
  return (
    <ul className="chat-quotes" aria-label="Quotes">
      {quotes.map((quote) => {
        const lines = quote.text.split("\n").length;
        return (
          <li key={quote.id} className="chat-quote">
            <div className="chat-quote-source">
              <span>{quote.source}</span>
              {quote.code && onEditComment && (
                <IconButton
                  type="button"
                  label={`Edit comment for ${quote.source}`}
                  onClick={(event) => {
                    editButton.current = event.currentTarget;
                    setEditing(quote.id);
                  }}
                >
                  <Pencil aria-hidden />
                </IconButton>
              )}
              <span className="chat-quote-remove">
                <IconButton
                  type="button"
                  label={
                    quote.code
                      ? `Remove comment for ${quote.source}`
                      : "Remove quote"
                  }
                  onClick={() => {
                    try {
                      onRemove(quote.id);
                      setRemoveFailure(false);
                    } catch {
                      setRemoveFailure(true);
                    }
                  }}
                >
                  <X aria-hidden />
                </IconButton>
              </span>
            </div>
            {quote.code && (
              <code className="block rounded-sm bg-accent px-2 font-mono wrap-anywhere whitespace-pre-wrap">
                {quote.code.lineText}
              </code>
            )}
            {editing === quote.id && onEditComment ? (
              <LineCommentForm
                label={`Edit comment for ${quote.source}`}
                initialText={quote.text}
                onCancel={finishEdit}
                onSave={(body) => {
                  onEditComment(quote.id, body);
                  finishEdit();
                }}
              />
            ) : (
              <>
                <p className="chat-quote-text">{quote.text}</p>
                {lines > 2 && (
                  <span className="chat-quote-lines">{lines} lines</span>
                )}
              </>
            )}
          </li>
        );
      })}
      {removeFailure && (
        <li role="alert">
          Couldn’t remove the comment. It is still in your message box.
        </li>
      )}
    </ul>
  );
}
