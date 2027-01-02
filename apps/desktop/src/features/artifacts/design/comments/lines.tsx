/** The lines of the field itself. Each hook answers null when it has nothing to say. */
import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { useActions } from "../work/actions";
import { WorkContext } from "../work/context";
import { phaseOf } from "../work/phase";
import { BesideChatContext } from "./beside";
import { CommentsContext } from "./context";
import { FieldLine, NeedsYou } from "./FieldLine";
import { sendingWords } from "./part";
import { Unchanged } from "./unchanged";
import { useLeaves } from "./use-leaves";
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
  // An approval is not to be covered by a notice.
  const asks = useContext(WorkContext)?.jobs.some(
    (job) => phaseOf(job) === "asks",
  );
  const hold = useLeaves(comments?.removed, () => comments?.forget());
  if (!comments?.removed || asks) return null;
  return (
    <FieldLine hold={hold} actions={action("Undo", () => void comments.undo())}>
      Deleted a comment.
    </FieldLine>
  );
}

export function useFailedLine() {
  const comments = useOwnField();
  if (!comments?.send.failed) return null;
  return (
    <FieldLine mark={<DesktopIcon name="TriangleAlert" size={14} />} wrap>
      Not sent. {comments.send.why}
    </FieldLine>
  );
}

export function useCannotAnswerLine() {
  const comments = useOwnField();
  if (!comments) return null;
  const { row, setMenu } = comments.send;
  const off = row?.off;
  if (!off) return null;
  return (
    <FieldLine
      mark={<DesktopIcon name="TriangleAlert" size={14} />}
      actions={action("Choose another", () => setMenu(true))}
    >
      {row.name} cannot answer: {off.replace(/\.$/, "")}.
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
  const actions = useActions(useContext(WorkContext));
  const [hidden, setHidden] = useState<string | null>(null);
  const last = comments?.send.requests.at(-1);
  if (!comments || !last?.ask) return null;
  const seen =
    hidden === last.request_id ||
    localStorage.getItem(seenKey(comments.artifactId)) === last.request_id;
  const failed = last.state === "stopped" || last.state === "unanswered";
  // A pending save has its notice. A turn that only asked back has its question card.
  const answered =
    last.state === "answered" &&
    last.answer != null &&
    last.result?.number == null &&
    last.waiting_version == null;
  if (seen || (!answered && !failed)) return null;
  const hide = () => {
    localStorage.setItem(seenKey(comments.artifactId), last.request_id);
    setHidden(last.request_id);
  };
  const again = () =>
    void actions.sendAgain(
      [last],
      comments.send.chosen,
      comments.send.found?.continues?.chat_id ?? null,
    );
  const line = (
    <FieldLine
      mark={
        <AnswererMark
          harness={last.harness}
          agentId={last.agent_id}
          name={last.answered_by}
        />
      }
      actions={
        <>
          {failed && last.again && action("Try again", again)}
          <IconButton label="Hide" size="icon-compact" onClick={hide}>
            <DesktopIcon name="X" />
          </IconButton>
        </>
      }
      wrap
    >
      {failed ? (
        `${last.answered_by} did not finish.${
          actions.failure ? ` ${actions.failure}` : ""
        }`
      ) : (
        <Unchanged said={last.answer ?? null} />
      )}
    </FieldLine>
  );
  return failed ? <NeedsYou>{line}</NeedsYou> : line;
}
