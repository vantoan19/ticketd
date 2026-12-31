/** The lines of the field itself. Each hook answers null when it has nothing to say. */
import { useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { BesideChatContext } from "./beside";
import { CommentsContext } from "./context";
import { FieldLine } from "./FieldLine";
import { sendingWords } from "./part";

export function useRemovedLine() {
  const comments = useContext(CommentsContext);
  if (!comments?.removed) return null;
  return (
    <FieldLine
      actions={
        <Button
          type="button"
          variant="ghost"
          size="control"
          onClick={() => void comments.undo()}
        >
          Undo
        </Button>
      }
    >
      Deleted a comment.
    </FieldLine>
  );
}

export function useFailedLine() {
  const comments = useContext(CommentsContext);
  // Beside a Chat, the Chat's own box says what happened to a Send.
  const inChat = !!useContext(BesideChatContext);
  if (!comments?.send.failed || inChat) return null;
  return (
    <FieldLine mark={<DesktopIcon name="TriangleAlert" size={14} />}>
      Not sent. Your comments still wait.
    </FieldLine>
  );
}

export function useOnTheWayLine() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  const sending = comments?.waiting.find((each) => each.sending)?.sending;
  if (!sending || inChat) return null;
  return <FieldLine>{sendingWords(sending)}</FieldLine>;
}
