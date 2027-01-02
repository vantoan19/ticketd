import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";

/** How long after the last key a text is saved, should the window close. */
const IDLE = 800;

/**
 * A text of the draft. It is saved on Enter, on leaving and after a pause, so
 * that it survives closing ticketd. A name that `refuse` turns down stays in
 * the box with the reason under it.
 */
export function DraftText({
  label,
  value,
  onSave,
  refuse,
  area = false,
  required = false,
  hideLabel = false,
  placeholder,
  note,
  focus = false,
  bare = false,
}: {
  /** The box alone, for a place that names it itself. */
  bare?: boolean;
  label: string;
  value: string;
  onSave: (text: string) => void;
  refuse?: (text: string) => string | null;
  area?: boolean;
  required?: boolean;
  hideLabel?: boolean;
  placeholder?: string;
  note?: ReactNode;
  focus?: boolean;
}) {
  const id = useId();
  const [typed, setTyped] = useState<string | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const box = useRef<HTMLInputElement>(null);
  /** What was last handed to `onSave`. */
  const [sent, setSent] = useState<string | null>(null);
  const latest = useRef({ typed, value, onSave, refuse });
  useEffect(() => {
    latest.current = { typed, value, onSave, refuse };
  });

  /** Saves what was typed; false when it was turned down. */
  function commit() {
    const { typed, value, onSave, refuse } = latest.current;
    if (typed === null) return true;
    const text = area ? typed : typed.trim();
    if (text === value || (required && !text)) return true;
    const why = refuse?.(text) ?? null;
    setRefused(why);
    if (!why) {
      setSent(text);
      onSave(text);
    }
    return !why;
  }
  const commitNow = useRef(commit);
  useEffect(() => {
    commitNow.current = commit;
  });

  // A saved text left in the box makes way for a newer one, such as the Chat's.
  const [shown, setShown] = useState(value);
  if (shown !== value) {
    setShown(value);
    if (typed !== null && typed === sent) setTyped(null);
  }
  useEffect(() => {
    if (typed === null) return;
    const timer = setTimeout(() => commitNow.current(), IDLE);
    return () => clearTimeout(timer);
  }, [typed]);
  useEffect(
    () => () => {
      commitNow.current();
    },
    [],
  );
  useEffect(() => {
    if (!focus) return;
    const timer = setTimeout(() => {
      box.current?.focus();
      box.current?.select();
    });
    return () => clearTimeout(timer);
  }, [focus]);

  const props = {
    id,
    value: typed ?? value,
    placeholder,
    "aria-invalid": refused ? (true as const) : undefined,
    "aria-describedby": refused ? `${id}-why` : undefined,
    onChange: (
      event: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>,
    ) => {
      setTyped(event.target.value);
      setRefused(null);
    },
    onBlur: () => {
      if (commit()) setTyped(null);
    },
  };
  return (
    <label className={bare ? "tpl-bare" : "flow-panel-section"} htmlFor={id}>
      <span className={hideLabel || bare ? "sr-only" : undefined}>{label}</span>
      {area ? (
        <Textarea {...props} rows={4} />
      ) : (
        <Input
          {...props}
          ref={box}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing)
              if (commit()) setTyped(null);
            if (event.key === "Escape" && typed !== null) {
              event.stopPropagation();
              setTyped(null);
              setRefused(null);
            }
          }}
        />
      )}
      {refused && (
        <span id={`${id}-why`} className="wf-refused" role="alert">
          {refused}
        </span>
      )}
      {note && <small>{note}</small>}
    </label>
  );
}

/**
 * A long text of the draft, in the app's editor. The editor reports only what
 * the person changed, so opening a text and leaving it writes nothing.
 */
export function DraftMarkdown({
  label,
  value,
  onSave,
}: {
  label: string;
  value: string;
  onSave: (text: string) => void;
}) {
  return (
    <LazyMarkdownEditor
      label={label}
      value={value}
      onChange={(text) => {
        if (text !== value) onSave(text);
      }}
      chrome="compact"
      showAttachmentButton={false}
      attachmentCaptureUnavailable="Add attachments after using the template."
    />
  );
}
