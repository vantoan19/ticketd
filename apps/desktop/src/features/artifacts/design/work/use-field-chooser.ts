import { useContext } from "react";
import { BesideChatContext } from "../comments/beside";
import { CommentsContext } from "../comments/context";

/** Opens the list of who answers, where there is a field to show it. */
export function useFieldChooser() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  return comments?.writable && !inChat
    ? () => comments.send.setMenu(true)
    : null;
}
