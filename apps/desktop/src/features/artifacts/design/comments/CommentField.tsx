/**
 * The field at the bottom of the canvas: who answers, what waits, your words and Send.
 */
import {
  useCallback,
  useContext,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Square } from "@/lib/icons";
import { ArrowUp } from "@/lib/icons";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { destinationsOf } from "../design-model";
import { questionOfChosen } from "../questions/use-questions";
import { HandContext } from "../hand/context";
import { useActions } from "../work/actions";
import { WorkContext } from "../work/context";
import type { CanvasComments } from "./context";
import { lookingAt } from "./looking";
import { FieldPictures, PictureClip } from "./FieldPictures";
import { takePictures, useFieldPictures } from "./pictures";
import { savesFirst } from "./saves-first";
import { toSend } from "./use-send";
import { WhoAnswers } from "./WhoAnswers";

/** The screen the person is at. The canvas marks it on its viewer as it moves. */
function useHere(viewer: Element | null) {
  const subscribe = useCallback(
    (changed: () => void) => {
      const watch = new MutationObserver(changed);
      if (viewer) watch.observe(viewer, { attributeFilter: ["data-here"] });
      return () => watch.disconnect();
    },
    [viewer],
  );
  return useSyncExternalStore(
    subscribe,
    () => viewer?.getAttribute("data-here") ?? null,
  );
}

/** What was typed, by Design, so that leaving the canvas loses nothing. */
const typed = new Map<string, string>();

export function CommentField({
  tight,
  inChat,
  comments,
  viewer,
}: {
  /** A narrow canvas has no room to name the screen in the hint. */
  tight: boolean;
  /** The canvas the field belongs to, wherever it stands. */
  viewer: Element | null;
  /** The comments wait in the Chat's box, so there is no second field here. */
  inChat: boolean;
  comments: CanvasComments;
}) {
  const [words, setWords] = useState(
    () => typed.get(comments.artifactId) ?? "",
  );
  const [listed, setListed] = useState(false);
  // In the Discussion what waits stands as rows; on the canvas a chip opens them.
  const inTalk = !!useContext(PreviewDiscussionContext)?.fieldPlace;
  const row = useRef<HTMLFormElement | null>(null);
  const here = useHere(viewer);
  const unsaved = useContext(HandContext)?.unsaved ?? 0;
  const { waiting, held, send, design, artifactId } = comments;
  const actions = useActions(useContext(WorkContext));
  const { working } = send;
  const pictures = useFieldPictures(artifactId, row);
  const write = (value: string) => {
    typed.set(artifactId, value);
    setWords(value);
  };
  if (inChat || !comments.writable) return null;
  const at = design && here ? destinationsOf(design).get(here)?.title : null;
  const count = toSend(waiting).length + held.length;
  const shown = waiting.length + held.length;
  const said = words.trim();
  // Words with no place, while the one you write to asks, are its answer.
  const asked = count
    ? null
    : questionOfChosen(comments.questions, send.chosen);
  const attached = pictures.items.length > 0;
  const ready =
    !!(count || said) &&
    !!send.chosen &&
    !send.busy &&
    pictures.items.every((item) => item.state === "ready");
  const go = async () => {
    if (!ready) return;
    let sent: boolean;
    if (count) sent = await comments.sendAll(said || undefined);
    else {
      const taken = takePictures(artifactId);
      if (!taken) return;
      sent = await send.send(
        [],
        said,
        asked ? undefined : lookingAt(viewer, design),
        asked ?? undefined,
        taken.files,
      );
      if (sent) taken.sent();
    }
    // What was typed while it went stays.
    if (sent && typed.get(artifactId)?.trim() === said) write("");
  };
  return (
    <>
      {(inTalk || listed) && shown > 0 && (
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
          {held.map((each) => (
            <li key={`held-${each.discussion_id}`}>
              <DesktopIcon name="MessageSquare" size={14} />
              <button
                type="button"
                onClick={() => comments.openPin(each.discussion_id, true)}
              >
                {each.words}
              </button>
            </li>
          ))}
        </ul>
      )}
      <FieldPictures pictures={pictures} busy={send.busy} />
      <form
        ref={row}
        className="design-field-row"
        {...pictures.field}
        onSubmit={(event) => {
          event.preventDefault();
          void go();
        }}
      >
        <WhoAnswers send={send} />
        {(actions.failure || pictures.failure) && (
          <span role="alert">{actions.failure || pictures.failure}</span>
        )}
        {!inTalk && shown > 0 && (
          <Button
            type="button"
            variant="ghost"
            size="control"
            data-comments=""
            aria-expanded={listed}
            aria-label={shown === 1 ? "1 comment" : `${shown} comments`}
            onClick={() => setListed(!listed)}
          >
            <DesktopIcon name="MessageSquare" />
            {shown}
          </Button>
        )}
        <textarea
          rows={1}
          aria-label="Ask"
          placeholder={
            attached && !count
              ? "What should happen with it?"
              : working
                ? "Queue a change…"
                : shown
                  ? "Add anything else…"
                  : asked
                    ? `Answer ${asked.asked_by}, or ask for something else…`
                    : at
                      ? tight
                        ? "Click a part, or ask…"
                        : `Click a part to comment, or ask about ${at}…`
                      : "Ask for a change or a new screen…"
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
        <PictureClip pictures={pictures} busy={send.busy} />
        {/* Stop stands alone until there is something to queue. */}
        {working && (
          <Button
            type="button"
            variant={ready ? "ghost" : "secondary"}
            size="control"
            onClick={() => void actions.stop(working)}
          >
            <Square className="chat-stop-mark" fill="currentColor" />
            Stop
          </Button>
        )}
        {(!working || ready) && (
          <Button
            type="submit"
            size="control"
            variant={ready && !working ? "default" : "secondary"}
            data-field-send=""
            title={working ? undefined : savesFirst(unsaved, send.requests)}
            disabled={!ready}
          >
            {working ? "Queue" : "Send"}
            {working ? (
              <DesktopIcon name="ListPlus" size={14} />
            ) : (
              <ArrowUp aria-hidden />
            )}
          </Button>
        )}
      </form>
    </>
  );
}
