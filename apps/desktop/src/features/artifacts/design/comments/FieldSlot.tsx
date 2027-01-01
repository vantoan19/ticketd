/** The field's place: at the bottom of the canvas, or at the end of the conversation. */
import {
  isValidElement,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { Button } from "@/components/ui/button";
import { useOutOfSight } from "@/lib/back-layers";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { TIGHT } from "../canvas/camera";
import { useChangesLine } from "../changes/use-changes-line";
import { useElementSize } from "../use-design";
import { BesideChatContext } from "./beside";
import { CommentField } from "./CommentField";
import { CommentsContext } from "./context";
import { useWorkLine } from "../work/use-work-line";
import { FieldLine, NeedsYou } from "./FieldLine";
import { useHandLine } from "../hand/HandLine";
import { useQuestionLine } from "../questions/use-question-line";
import {
  useAskedLine,
  useCannotAnswerLine,
  useFailedLine,
  useNewChatLine,
  useOnTheWayLine,
  useRemovedLine,
} from "./lines";

const DISCUSSION_BUTTONS =
  '[data-artifact-discussion], [aria-label="Close Discussion"]';

export function FieldSlot() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  const sendAll = comments?.sendAll;
  // One field, moved between the canvas and the conversation with all it holds.
  const discussion = useContext(PreviewDiscussionContext);
  const place = discussion?.fieldPlace ?? null;
  const moving =
    comments && discussion?.marks?.relocating ? discussion.marks : null;
  const [host] = useState(() => {
    const element = document.createElement("div");
    element.className = "design-field-host";
    return element;
  });
  const [own, setOwn] = useState<HTMLDivElement | null>(null);
  const target = place ?? own;
  // Whether you were writing, so that closing the conversation leaves you at it.
  const writing = useRef(false);
  useEffect(() => {
    const moved = ({ target }: Event) => {
      if (!(target instanceof Element)) return;
      if (host.contains(target)) writing.current = true;
      // The Discussion's own buttons only move the field.
      else if (!target.closest(DISCUSSION_BUTTONS)) writing.current = false;
    };
    document.addEventListener("focusin", moved, true);
    document.addEventListener("pointerdown", moved, true);
    return () => {
      document.removeEventListener("focusin", moved, true);
      document.removeEventListener("pointerdown", moved, true);
    };
  }, [host]);
  useLayoutEffect(() => {
    if (!target) return;
    target.append(host);
    // Opening the conversation, you write at its end.
    if (target === place || writing.current)
      host.querySelector("textarea")?.focus({ preventScroll: true });
    return () => host.remove();
  }, [target, place, host]);
  const viewer = own?.closest(".design-viewer") ?? null;
  const { width } = useElementSize(viewer as HTMLElement | null);
  const tight = !place && width > 0 && width < TIGHT;
  // Keys are for the Design in sight, by the same rule as Back and Escape.
  const unseen = useOutOfSight();
  // Letters typed on the canvas are words for the field.
  useEffect(() => {
    const letters = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.defaultPrevented || !/^\p{L}$/u.test(event.key)) return;
      const from = event.target instanceof Element ? event.target : null;
      if (!viewer || !from) return;
      // Right after opening, the focus is still on what holds the canvas.
      const around = from.contains(viewer);
      if (!around && from.closest(".design-viewer") !== viewer) return;
      if (unseen || viewer.closest("[inert], [hidden]")) return;
      if (from.closest("textarea, input, [contenteditable]")) return;
      const field = host.querySelector("textarea");
      if (!field) return;
      // Before the app's shortcuts read it; the letter still lands in the field.
      event.stopPropagation();
      field.focus();
    };
    window.addEventListener("keydown", letters, true);
    return () => window.removeEventListener("keydown", letters, true);
  }, [host, viewer, unseen]);
  // Ctrl and Enter send what waits, from anywhere on the canvas.
  useEffect(() => {
    if (!sendAll) return;
    const keys = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey)) return;
      const from = event.target instanceof Element ? event.target : null;
      if (event.defaultPrevented || !viewer || !from) return;
      // Another Design's canvas may be mounted beside this one, or behind it.
      if (from.closest(".design-viewer") !== viewer) return;
      if (unseen || viewer.closest("[inert], [hidden]")) return;
      if (from.closest("textarea, input, [data-box-part]")) return;
      event.preventDefault();
      void sendAll();
    };
    document.addEventListener("keydown", keys);
    return () => document.removeEventListener("keydown", keys);
  }, [sendAll, viewer, unseen]);
  const changes = useChangesLine(viewer);
  // One line says what happened: the first with something to say, and what needs the
  // person before what can wait. A ticket writes its line as a hook in its own folder
  // and adds it at its place; every hook runs each time.
  const failed = useFailedLine();
  const cannot = useCannotAnswerLine();
  const hand = useHandLine();
  const removed = useRemovedLine();
  const working = useWorkLine();
  const onTheWay = useOnTheWayLine();
  const answered = useAskedLine();
  const needs = [working, answered].filter(
    (line) =>
      isValidElement<{ first?: boolean }>(line) && line.type === NeedsYou,
  );
  const line = [
    moving && (
      <FieldLine
        wrap
        actions={
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={moving.cancel}
          >
            Cancel
          </Button>
        }
      >
        Select a spot on this version. Esc cancels.
      </FieldLine>
    ),
    // an Agent asks
    needs.find(
      (each) => isValidElement<{ first?: boolean }>(each) && each.props.first,
    ),
    failed,
    // who was chosen cannot answer
    cannot,
    // failed, stopped, at a limit
    ...needs,
    // your own unsaved edits
    hand,
    // a deleted comment or note, with Undo
    removed,
    working,
    onTheWay,
    // what the last request brought
    answered,
    changes,
  ].find(Boolean);
  // Before and now are about the canvas, so they stay on it.
  const below = place && line === changes ? changes : null;
  // An Agent's question stands over it; in the conversation it is asked there.
  const asked = useQuestionLine();
  const question = place ? null : asked;
  // Said under that line: it is about where the words go, not about what happened.
  const newChat = useNewChatLine();
  // Where no comments are written, the line stands alone.
  const field = (comments || line) && (
    <>
      {question}
      {!below && line}
      {comments && newChat}
      {comments && (
        <CommentField
          tight={tight}
          inChat={inChat}
          comments={comments}
          viewer={viewer}
        />
      )}
    </>
  );
  return (
    <div className="design-foot">
      <div ref={setOwn} className="design-field" data-float="" data-box-part="">
        {below}
      </div>
      {createPortal(field, host)}
    </div>
  );
}
