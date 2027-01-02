import { useRef, useState } from "react";
import { LineCommentForm } from "./LineComment";
import { useLineCommentRecipient } from "./line-comment-rows";
import { useQuotes } from "./quotes";
import type { SelectionCommentAnchor } from "./selection-comment-anchors";

export type OnSelectionComment = (
  location: SelectionCommentAnchor["location"],
  label: string,
  excerpt?: string,
) => void;

export function useSelectionComments(
  chatId: string | undefined,
  source: SelectionCommentAnchor["source"] | undefined,
  onShowDraft?: () => void,
) {
  const [active, setActive] = useState<{
    anchor: SelectionCommentAnchor;
    label: string;
  }>();
  const trigger = useRef<HTMLElement>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const recipient = useLineCommentRecipient(chatId);
  const { addSelectionComment } = useQuotes(chatId ?? "", Boolean(chatId));
  const close = () => {
    setActive(undefined);
    trigger.current?.focus({ preventScroll: true });
  };
  const select: OnSelectionComment = (location, label, excerpt) => {
    if (!source) return;
    if (active) {
      textarea.current?.focus({ preventScroll: true });
      return;
    }
    trigger.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    setActive({
      anchor: { source, recipient: recipient(), location, excerpt },
      label,
    });
  };
  return {
    select: chatId && source ? select : undefined,
    form: active && (
      <div className="shrink-0 px-3 py-1">
        <LineCommentForm
          label={active.label}
          inputRef={textarea}
          onCancel={close}
          onSave={(text) => {
            addSelectionComment(active.anchor, text);
            close();
            onShowDraft?.();
          }}
        />
      </div>
    ),
  };
}
