/**
 * The field at the bottom of the canvas: who answers, what waits, your words and Send.
 */
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { ArrowUp } from "@/lib/icons";
import type { CanvasComments } from "./context";
import { lookingAt } from "./looking";
import { toSend } from "./use-send";
import { WhoAnswers } from "./WhoAnswers";

/** What was typed, by Design, so that leaving the canvas loses nothing. */
const typed = new Map<string, string>();

export function CommentField({
  inChat,
  comments,
}: {
  /** The comments wait in the Chat's box, so there is no second field here. */
  inChat: boolean;
  comments: CanvasComments;
}) {
  const [words, setWords] = useState(
    () => typed.get(comments.artifactId) ?? "",
  );
  const [listed, setListed] = useState(false);
  const { waiting, send, design, artifactId } = comments;
  const write = (value: string) => {
    typed.set(artifactId, value);
    setWords(value);
  };
  if (inChat || !comments.writable) return null;
  const count = toSend(waiting).length;
  const said = words.trim();
  const ready = !!(count || said) && !!send.chosen && !send.busy;
  const go = async (viewer: Element | null) => {
    if (!ready) return;
    const sent = count
      ? await comments.sendAll(said || undefined)
      : await send.send([], said, lookingAt(viewer, design));
    // What was typed while it went stays.
    if (sent && typed.get(artifactId)?.trim() === said) write("");
  };
  return (
    <>
      {listed && waiting.length > 0 && (
        <ul className="design-tray" aria-label="Waiting comments">
          {waiting.map((each) => (
            <li key={each.discussion_id}>
              <DesktopIcon name="MessageSquare" size={14} />
              <button type="button" onClick={() => comments.show(each)}>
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
                  onClick={() => void comments.remove(each.discussion_id)}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              )}
            </li>
          ))}
        </ul>
      )}
      <form
        className="design-field-row"
        onSubmit={(event) => {
          event.preventDefault();
          void go(event.currentTarget.closest(".design-viewer"));
        }}
      >
        <WhoAnswers send={send} />
        {waiting.length > 0 && (
          <Button
            type="button"
            variant="ghost"
            size="control"
            data-comments=""
            aria-expanded={listed}
            aria-label={
              waiting.length === 1 ? "1 comment" : `${waiting.length} comments`
            }
            onClick={() => setListed(!listed)}
          >
            <DesktopIcon name="MessageSquare" />
            {waiting.length}
          </Button>
        )}
        <textarea
          rows={1}
          aria-label="Ask"
          placeholder={
            waiting.length
              ? "Add anything else…"
              : "Click a part to comment, or ask for a change…"
          }
          value={words}
          onChange={(event) => write(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") event.currentTarget.blur();
            if (event.key !== "Enter" || event.shiftKey) return;
            if (event.nativeEvent.isComposing) return;
            event.preventDefault();
            event.currentTarget.form?.requestSubmit();
          }}
        />
        <Button
          type="submit"
          size="control"
          variant={ready ? "default" : "secondary"}
          data-field-send=""
          disabled={!ready}
        >
          {count > 1 ? `Send ${count}` : "Send"}
          <ArrowUp aria-hidden />
        </Button>
      </form>
    </>
  );
}
