/** The field's place at the bottom of the canvas, and the sheet above it. */
import { useContext, useEffect } from "react";
import { useChangesLine } from "../changes/use-changes-line";
import { BesideChatContext } from "./beside";
import { CommentField } from "./CommentField";
import { CommentsContext } from "./context";
import { useWorkLine } from "../work/use-work-line";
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

export function FieldSlot() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  const sendAll = comments?.sendAll;
  const sheet = comments?.setSheet;
  // Letters typed on the canvas are words for the field.
  useEffect(() => {
    const letters = (event: KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      if (event.defaultPrevented || !/^\p{L}$/u.test(event.key)) return;
      const from = event.target instanceof Element ? event.target : null;
      const viewer = from?.closest(".design-viewer");
      if (!viewer || from?.closest("textarea, input, [contenteditable]"))
        return;
      const field = viewer.querySelector<HTMLTextAreaElement>(
        ".design-field textarea",
      );
      if (!field) return;
      // Before the app's shortcuts read it; the letter still lands in the field.
      event.stopPropagation();
      field.focus();
    };
    window.addEventListener("keydown", letters, true);
    return () => window.removeEventListener("keydown", letters, true);
  }, []);
  // Ctrl and Enter send what waits, from anywhere on the canvas.
  useEffect(() => {
    if (!sendAll) return;
    const keys = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey)) return;
      const from = event.target instanceof Element ? event.target : null;
      if (event.defaultPrevented || !from?.closest(".design-viewer")) return;
      if (from.closest("textarea, input, [data-box-part]")) return;
      event.preventDefault();
      void sendAll();
    };
    document.addEventListener("keydown", keys);
    return () => document.removeEventListener("keydown", keys);
  }, [sendAll]);
  // At most one line stands above the field: the first of these with something
  // to say. A ticket writes its line as a hook in its own folder and adds it
  // at its place; every hook runs each time.
  const lines = [
    // a Send that failed
    useFailedLine(),
    // who was chosen cannot answer
    useCannotAnswerLine(),
    // your own unsaved edits (T-AX750)
    useHandLine(),
    // an Agent's question waits for you (T-AX747)
    useQuestionLine(),
    // a deleted comment or note, with Undo: never over what needs the person
    useRemovedLine(),
    // an Agent works, asks or was stopped (T-UB1206, T-AX747)
    useWorkLine(),
    useOnTheWayLine(),
    // what the last request brought (T-UB1201, T-UB1205)
    useAskedLine(),
    useChangesLine(),
  ];
  const line = lines.find(Boolean);
  // Said under that line: it is about where the words go, not about what happened.
  const newChat = useNewChatLine();
  // Where no comments are written, the line stands alone.
  if (!comments)
    return line ? (
      <div className="design-foot">
        <div className="design-field" data-float="" data-box-part="">
          {line}
        </div>
      </div>
    ) : null;
  return (
    <div className="design-foot">
      <div className="design-sheet" ref={sheet} />
      <div className="design-field" data-float="" data-box-part="">
        {line}
        {newChat}
        <CommentField inChat={inChat} comments={comments} />
      </div>
    </div>
  );
}
