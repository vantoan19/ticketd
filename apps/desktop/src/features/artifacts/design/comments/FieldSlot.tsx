/** The field's place at the bottom of the canvas, and the sheet above it. */
import { useContext, useEffect } from "react";
import { BesideChatContext } from "./beside";
import { CommentField } from "./CommentField";
import { CommentsContext } from "./context";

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
  if (!comments) return null;
  return (
    <div className="design-foot">
      <div className="design-sheet" ref={sheet} />
      <CommentField
        inChat={inChat}
        waiting={comments.waiting}
        send={comments.send}
        removed={!!comments.removed}
        onSend={() => void comments.sendAll()}
        onOpen={comments.show}
        onDelete={(each) => void comments.remove(each.discussion_id)}
        onUndo={() => void comments.undo()}
      />
    </div>
  );
}
