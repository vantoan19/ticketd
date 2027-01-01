import { useRef, useState } from "react";
import { MessageSquarePlus } from "@/lib/icons";
import { LineCommentForm } from "./LineComment";
import { useQuotes } from "./quotes";

type CommentRow = {
  path: string;
  line: number;
  text: string;
  side?: "old" | "new";
  patch?: string;
};

function lineLabel({ line, side }: CommentRow) {
  return `Comment on line ${line}${side === "old" ? " (before)" : ""}`;
}

function lineSource({ path, line, side }: CommentRow) {
  return `${path}:${line}${side === "old" ? " (before)" : ""}`;
}

export function useLineCommentRows(
  chatId: string | undefined,
  onShowDraft?: (() => void) | undefined,
) {
  const [selected, setSelected] = useState<CommentRow | null>(null);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const { addComment, quotes } = useQuotes(chatId ?? "", Boolean(chatId));
  const isSelected = (row: CommentRow) =>
    selected?.line === row.line &&
    selected.side === row.side &&
    selected.path === row.path &&
    selected.patch === row.patch;
  const close = () => {
    setSelected(null);
    trigger.current?.focus({ preventScroll: true });
  };
  if (!chatId) return undefined;
  return {
    action: (row: CommentRow) => (
      <button
        type="button"
        className="diff-line-add line-comment-button"
        aria-label={lineLabel(row)}
        aria-expanded={isSelected(row)}
        onClick={(event) => {
          trigger.current = event.currentTarget;
          setSelected(row);
        }}
      >
        <MessageSquarePlus size={12} aria-hidden />
      </button>
    ),
    editor: (row: CommentRow) => {
      const waiting = quotes.filter(
        (quote) =>
          quote.source === lineSource(row) && quote.code?.lineText === row.text,
      );
      const writing = selected && isSelected(row) && (
        <LineCommentForm
          label={lineLabel(selected)}
          onCancel={close}
          onSave={(body) => {
            addComment(lineSource(selected), selected.text, body);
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
