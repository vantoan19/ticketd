/** The field's place at the bottom of the canvas, and the sheet above it. */
import { useContext, useEffect } from "react";
import { BesideChatContext } from "./beside";
import { CommentField } from "./CommentField";
import { CommentsContext } from "./context";
import { useWorkLine } from "../work/use-work-line";
import { useFailedLine, useOnTheWayLine, useRemovedLine } from "./lines";

export function FieldSlot() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  const sendAll = comments?.sendAll;
  const sheet = comments?.setSheet;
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
    // a deleted comment or note, with Undo
    useRemovedLine(),
    // a Send that failed
    useFailedLine(),
    // your own unsaved edits (T-AX750)
    // an Agent works, asks or was stopped (T-UB1206, T-AX747)
    useWorkLine(),
    useOnTheWayLine(),
    // what the last request brought (T-UB1201, T-UB1205)
  ];
  const line = lines.find(Boolean);
  // Where nothing can be said, as on an older version, only the line stands.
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
        <CommentField
          inChat={inChat}
          waiting={comments.waiting}
          send={comments.send}
          onSend={() => void comments.sendAll()}
          onOpen={comments.show}
          onDelete={(each) => void comments.remove(each.discussion_id)}
        />
      </div>
    </div>
  );
}
