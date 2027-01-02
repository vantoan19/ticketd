import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Textarea } from "@/components/ui/textarea";

export type WordSelection = { start: number; end: number; excerpt: string };

export function WordsReview({
  label,
  read,
  onComment,
  sticky = false,
}: {
  label: string;
  read: () => string | Promise<string>;
  onComment: (selection: WordSelection) => void;
  sticky?: boolean;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const [reading, setReading] = useState(false);
  const [panel, setPanel] = useState<{
    text: string;
    label: string;
    onComment: typeof onComment;
  }>();
  const [selected, setSelected] = useState<WordSelection>();
  const [failed, setFailed] = useState(false);
  useLayoutEffect(() => {
    if (panel) input.current?.focus();
  }, [panel]);

  async function open() {
    setReading(true);
    setFailed(false);
    try {
      const text = (await read()).replace(/\r\n?/g, "\n");
      setPanel({ text, label, onComment });
    } catch {
      setFailed(true);
    } finally {
      setReading(false);
    }
  }

  function close() {
    setPanel(undefined);
    setSelected(undefined);
    trigger.current?.focus({ preventScroll: true });
  }

  return (
    <div
      className={
        sticky
          ? "sticky top-0 left-0 z-10 bg-background px-3 py-1"
          : "min-w-0 shrink-0 px-3 py-1"
      }
    >
      <Button
        ref={trigger}
        type="button"
        variant="ghost"
        size="compact"
        aria-expanded={Boolean(panel)}
        disabled={reading}
        onClick={() => (panel ? close() : void open())}
      >
        {panel ? "Close words" : "Select words"}
      </Button>
      {failed && <p role="alert">Couldn’t read the words on this page.</p>}
      {panel &&
        (panel.text.trim() ? (
          <>
            <Textarea
              ref={input}
              className="max-h-56 resize-y"
              aria-label={panel.label}
              readOnly
              value={panel.text}
              onSelect={(event) => {
                const { selectionStart: start, selectionEnd: end } =
                  event.currentTarget;
                const excerpt = panel.text.slice(start, end);
                setSelected(
                  excerpt.trim() ? { start, end, excerpt } : undefined,
                );
              }}
            />
            <Button
              type="button"
              variant="ghost"
              size="compact"
              disabled={!selected}
              onClick={() => {
                if (!selected) return;
                close();
                panel.onComment(selected);
              }}
            >
              <DesktopIcon name="MessageSquarePlus" />
              Comment on selected words
            </Button>
          </>
        ) : (
          <p role="status">No selectable words on this page.</p>
        ))}
    </div>
  );
}
