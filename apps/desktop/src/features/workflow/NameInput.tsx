import { useLayoutEffect, useRef } from "react";

/** A status named right on its card. Enter keeps it, Escape or an empty name takes it back. */
export function NameInput({
  value,
  invalid,
  onText,
  onEnter,
  onLeave,
  onEscape,
}: {
  value: string;
  invalid: boolean;
  onText: (text: string) => void;
  onEnter: () => void;
  onLeave: () => void;
  onEscape: () => void;
}) {
  const field = useRef<HTMLInputElement>(null);
  // Escape took the name back: the box loses the focus while its card still fades out.
  const escaped = useRef(false);
  // After the click or key that opened it has finished moving focus.
  useLayoutEffect(() => {
    const id = setTimeout(() => {
      const input = field.current;
      // The person may already have placed the caret and started typing.
      if (!input || input === input.ownerDocument.activeElement) return;
      input.focus();
      input.select();
    }, 20);
    return () => clearTimeout(id);
  }, []);
  return (
    <input
      ref={field}
      className="wf-name"
      value={value}
      aria-label="Status name"
      aria-invalid={invalid || undefined}
      placeholder="Name"
      maxLength={80}
      onChange={(event) => onText(event.target.value)}
      onBlur={() => escaped.current || onLeave()}
      onKeyDown={(event) => {
        if (event.key === "Enter" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          onEnter();
        }
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.stopPropagation();
          escaped.current = true;
          onEscape();
        }
      }}
    />
  );
}
