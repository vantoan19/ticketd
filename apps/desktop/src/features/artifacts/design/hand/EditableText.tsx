/** A section title or a note while you write it, where it stands. */
import { useLayoutEffect, useRef } from "react";

export type Editing = {
  /** The canvas node: `title:ID` or `note:ID`. */
  node: string;
  words: string;
  /** Called once, with what was written. */
  done: (words: string) => void;
};

export function EditableText({
  editing,
  line,
  label,
}: {
  editing: Editing;
  /** One line, which Enter ends. */
  line?: boolean;
  label: string;
}) {
  const field = useRef<HTMLSpanElement>(null);
  const first = useRef(editing.words);
  useLayoutEffect(() => {
    const element = field.current!;
    element.textContent = first.current;
    element.focus({ preventScroll: true });
    const all = document.createRange();
    all.selectNodeContents(element);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(all);
  }, []);
  return (
    <span
      ref={field}
      className="design-editing"
      contentEditable="plaintext-only"
      suppressContentEditableWarning
      role="textbox"
      aria-label={label}
      aria-multiline={!line}
      tabIndex={0}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key !== "Escape" && !(event.key === "Enter" && line)) return;
        event.preventDefault();
        event.currentTarget.blur();
      }}
      onBlur={(event) =>
        editing.done(
          (
            event.currentTarget.innerText ??
            event.currentTarget.textContent ??
            ""
          ).trim(),
        )
      }
    />
  );
}
