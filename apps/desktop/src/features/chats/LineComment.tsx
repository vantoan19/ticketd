import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { Button } from "@/components/ui/button";
import "./diff-review.css";

export function LineCommentForm({
  label,
  initialText = "",
  draft,
  inputRef,
  shouldFocus,
  onSave,
  onCancel,
}: {
  label: string;
  initialText?: string;
  draft?: { text: string; onChange: (text: string) => void };
  inputRef?: RefObject<HTMLTextAreaElement | null>;
  shouldFocus?: () => boolean;
  onSave: (text: string) => void;
  onCancel: () => void;
}) {
  const [localText, setText] = useState(initialText);
  const text = draft?.text ?? localText;
  const [failed, setFailed] = useState(false);
  const localInput = useRef<HTMLTextAreaElement>(null);
  const input = inputRef ?? localInput;
  useLayoutEffect(() => {
    if (!shouldFocus || shouldFocus())
      input.current?.focus({ preventScroll: true });
  }, [input, shouldFocus]);

  function save() {
    if (!text.trim()) return;
    try {
      onSave(text.trim());
    } catch {
      setFailed(true);
    }
  }

  // This editor may also be rendered inside the Composer's form.
  return (
    <div
      className="diff-comment-draft"
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") onCancel();
        else if (
          event.key === "Enter" &&
          event.target === input.current &&
          !event.shiftKey
        )
          save();
        else return;
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      <div className="diff-comment-draft-body">
        <textarea
          ref={input}
          className="diff-comment-draft-input"
          aria-label={label}
          placeholder="What should change here?"
          rows={2}
          value={text}
          onChange={(event) => (draft?.onChange ?? setText)(event.target.value)}
        />
        {failed && (
          <p role="alert">
            Couldn’t save this comment. Your words are still here.
          </p>
        )}
      </div>
      <div className="diff-comment-draft-footer">
        <span className="text-muted-foreground">Waits in your message box</span>
        <div className="diff-comment-draft-actions">
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={onCancel}
          >
            Cancel
          </Button>
          <Button
            type="button"
            size="compact"
            disabled={!text.trim()}
            onClick={save}
          >
            {initialText ? "Save" : "Add to chat"}
          </Button>
        </div>
      </div>
    </div>
  );
}
