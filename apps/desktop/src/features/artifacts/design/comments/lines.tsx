/** The lines of the field itself. Each hook answers null when it has nothing to say. */
import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { BroughtLine } from "../changes/BroughtLine";
import { BesideChatContext } from "./beside";
import { CommentsContext } from "./context";
import { FieldLine } from "./FieldLine";
import { sendingWords } from "./part";
import { AnswererMark } from "./WhoAnswers";

function action(label: string, run: () => void) {
  return (
    <Button type="button" variant="ghost" size="control" onClick={run}>
      {label}
    </Button>
  );
}

/** Beside a Chat, the Chat's own box says what happened and who answers. */
function useOwnField() {
  const comments = useContext(CommentsContext);
  const inChat = !!useContext(BesideChatContext);
  return inChat || !comments?.writable ? null : comments;
}

export function useRemovedLine() {
  const comments = useContext(CommentsContext);
  if (!comments?.removed) return null;
  return (
    <FieldLine actions={action("Undo", () => void comments.undo())}>
      Deleted a comment.
    </FieldLine>
  );
}

export function useFailedLine() {
  const comments = useOwnField();
  if (!comments?.send.failed) return null;
  return (
    <FieldLine mark={<DesktopIcon name="TriangleAlert" size={14} />}>
      Not sent. {comments.send.why} What you wrote is still here.
    </FieldLine>
  );
}

export function useCannotAnswerLine() {
  const comments = useOwnField();
  if (!comments) return null;
  const { row, found, setMenu } = comments.send;
  const off = row?.off;
  const words = row
    ? off && `${row.name} cannot answer: ${off.replace(/\.$/, "")}.`
    : found?.away && `${found.away} Choose who continues with this Design.`;
  if (!words) return null;
  return (
    <FieldLine
      mark={<DesktopIcon name="TriangleAlert" size={14} />}
      actions={action(row ? "Choose another" : "Choose", () => setMenu(true))}
    >
      {words}
    </FieldLine>
  );
}

export function useOnTheWayLine() {
  const comments = useOwnField();
  const sending = comments?.waiting.find((each) => each.sending)?.sending;
  if (!sending) return null;
  return <FieldLine>{sendingWords(sending)}</FieldLine>;
}

export function useNewChatLine() {
  const comments = useOwnField();
  if (!comments) return null;
  const { row, found, chosen } = comments.send;
  if (!row || !chosen || row.kind === "chat") return null;
  const earlier = found?.continues?.title;
  // With nothing to continue and nothing to explain, there is nothing to warn of.
  if (!earlier && !row.uses) return null;
  return (
    <FieldLine
      mark={
        <AnswererMark
          harness={row.harness}
          agentId={row.agent_id}
          name={row.name}
        />
      }
    >
      {row.uses && `${row.name} uses ${row.uses}. `}Sending starts a new Chat
      {earlier ? ` that continues ${earlier}` : ""}.
    </FieldLine>
  );
}

const seenKey = (artifactId: string) => `ticketd.design-seen.${artifactId}`;

/**
 * What the last words typed on the canvas brought, until the next request, where
 * no new version says it itself (changes/ChangesLine).
 */
export function useAskedLine() {
  const comments = useOwnField();
  const [hidden, setHidden] = useState<string | null>(null);
  const last = comments?.send.requests.at(-1);
  if (!comments || !last?.ask) return null;
  const seen =
    hidden === last.request_id ||
    localStorage.getItem(seenKey(comments.artifactId)) === last.request_id;
  const failed = last.state === "stopped" || last.state === "unanswered";
  const answered = last.state === "answered" && last.result?.number == null;
  if (seen || (!answered && !failed)) return null;
  const hide = () => {
    localStorage.setItem(seenKey(comments.artifactId), last.request_id);
    setHidden(last.request_id);
  };
  const again = () =>
    void comments.send.send(last.comments.map((each) => each.discussion_id));
  return (
    <BroughtLine
      by={last.harness}
      mark={
        <AnswererMark
          harness={last.harness}
          agentId={last.agent_id}
          name={last.answered_by}
        />
      }
      words={
        failed
          ? `${last.answered_by} did not finish.`
          : (last.note ?? `${last.answered_by} answered.`)
      }
      actions={
        <>
          {failed && action("Try again", again)}
          <IconButton label="Hide" size="icon-compact" onClick={hide}>
            <DesktopIcon name="X" />
          </IconButton>
        </>
      }
    />
  );
}
