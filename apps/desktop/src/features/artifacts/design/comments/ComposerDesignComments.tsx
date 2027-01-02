/** The comments on the Design beside a Chat, waiting in that Chat's box. */
import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import type { ComposerDraft } from "@/features/chats/drafts";
import { designHand } from "@/lib/api/design-hand";
import { designWaiting, type DesignWaiting } from "@/lib/api/design-waiting";
import { useWorkspaceChange } from "@/lib/workspace-change";
import "@/features/chats/shared-notes.css";
import { ChatQuestionCard } from "../questions/ChatQuestionCard";
import { spokenQuestion, useDesignQuestions } from "../questions/use-questions";
import { useLeaves } from "./use-leaves";
import { BesideChatContext, takeWithWords, type BesideDesign } from "./beside";
import { keepFocusInField } from "./focus";
import { omitHeld } from "./on-the-way";
import { sendingWords } from "./part";
import { savesFirst } from "./saves-first";
import { heldBeside, toCarry, useSend, whatWaits } from "./use-send";
import { useWaiting } from "./use-waiting";

/** The edits by hand a Send would save first. */
function useUnsaved(artifactId: string) {
  const change = useWorkspaceChange();
  const [count, setCount] = useState(0);
  useEffect(() => {
    let stale = false;
    designHand.get(artifactId).then(
      (hand) => !stale && setCount(hand?.steps.length ?? 0),
      () => {},
    );
    return () => {
      stale = true;
    };
  }, [artifactId, change]);
  return count;
}

function Tray({ design, box }: { design: BesideDesign; box: ComposerDraft }) {
  const { waiting, reload } = useWaiting(design.artifactId);
  const send = useSend(design.artifactId, design.versionId);
  const [removed, setRemoved] = useState<
    { waiting: DesignWaiting } | { held: string } | null
  >(null);
  const hold = useLeaves(removed, () => setRemoved(null));
  const held = heldBeside(waiting, send.held);
  const count = toCarry(waiting, send.held).length;
  // What this Chat asked about the Design beside it.
  const question = spokenQuestion(
    useDesignQuestions(design.artifactId),
    `chat:${design.chatId}`,
  );
  const asked = question?.chat_id === design.chatId ? question : null;
  const unsaved = useUnsaved(design.artifactId);

  const remove = async (id: string) => {
    const waiting = await designWaiting.remove(id);
    setRemoved(waiting && { waiting });
    reload();
  };
  const removeHeld = (id: string) => {
    omitHeld(design.artifactId, [id], true);
    setRemoved({ held: id });
  };
  const undo = async () => {
    if (!removed) return;
    if ("held" in removed) {
      omitHeld(design.artifactId, [removed.held], false);
      setRemoved(null);
      return;
    }
    const { waiting: draft } = removed;
    await designWaiting.keep({
      artifact_id: design.artifactId,
      version_id: draft.version_id,
      discussion_id: draft.discussion_id,
      spot: draft.reply
        ? null
        : { member: draft.member, locator: draft.locator },
      words: draft.words,
      note: draft.note,
      revision: 0,
    });
    setRemoved(null);
    reload();
  };
  const sendAll = async (words?: string) => {
    const now = await whatWaits(design.artifactId);
    if (!now) return false;
    const sent = await send.send(toCarry(now, send.held), words);
    reload();
    return sent;
  };
  const answer = (words: string) =>
    asked ? send.send([], words, undefined, asked) : Promise.resolve(false);
  // The box's own Send takes the comments too: one message, its words as the text.
  // With no comment waiting, its words answer what this Chat asked.
  const taker = useRef<(words: string) => Promise<boolean>>(sendAll);
  useEffect(() => {
    taker.current = count ? sendAll : answer;
  });
  const takes = (count > 0 || !!asked) && !!send.chosen;
  useEffect(() => {
    if (!takes) return;
    return takeWithWords(
      box,
      async (words) => {
        if (!(await taker.current(words))) throw new Error("not sent");
      },
      count > 0,
    );
  }, [box, takes, count]);

  const card = asked && (
    <ChatQuestionCard
      question={asked}
      disabled={send.busy}
      onAnswer={(words) => {
        keepFocusInField();
        void answer(words);
      }}
    />
  );
  if (!waiting.length && !held.length && !removed)
    return (
      <>
        {card}
        {asked && send.failed && (
          <p role="alert" className="chat-notes-row">
            Not sent. {send.why}
          </p>
        )}
      </>
    );
  return (
    <>
      {card}
      <Tooltip content={savesFirst(unsaved, send.atWork)}>
        <div
          className="chat-notes-tray"
          role="group"
          aria-label={`Comments on ${design.title}`}
        >
          {waiting.map((each) => (
            <div key={each.discussion_id} className="chat-notes-row">
              <span className="chat-note-pin" data-color="purple">
                <DesktopIcon name="MessageSquare" size={14} />
              </span>
              <span className="chat-notes-text">
                {each.words}{" "}
                <span className="design-tray-part">
                  {each.locator.kind === "design" && each.locator.words}
                  {each.note && " · note"}
                </span>
              </span>
              {!each.sending && (
                <IconButton
                  type="button"
                  size="icon-row-action"
                  label="Delete comment"
                  onClick={() => void remove(each.discussion_id)}
                >
                  <DesktopIcon name="X" />
                </IconButton>
              )}
            </div>
          ))}
          {held.map((each) => (
            <div key={`held-${each.discussion_id}`} className="chat-notes-row">
              <span className="chat-note-pin" data-color="purple">
                <DesktopIcon name="MessageSquare" size={14} />
              </span>
              <span className="chat-notes-text">{each.words}</span>
              <IconButton
                type="button"
                size="icon-row-action"
                label="Remove comment"
                onClick={() => removeHeld(each.discussion_id)}
              >
                <DesktopIcon name="X" />
              </IconButton>
            </div>
          ))}
          {removed && (
            <p role="status" className="chat-notes-row" {...hold}>
              {"held" in removed
                ? "Removed a comment from Send."
                : "Deleted a comment."}
              <Button
                type="button"
                variant="ghost"
                size="control"
                onClick={() => void undo()}
              >
                Undo
              </Button>
            </p>
          )}
          {waiting.some((each) => each.sending) && (
            <p role="status" className="chat-notes-row">
              {sendingWords(waiting.find((each) => each.sending)!.sending!)}
            </p>
          )}
          {send.failed && (
            <p role="alert" className="chat-notes-row">
              Not sent. {send.why} Your comments still wait.
            </p>
          )}
        </div>
      </Tooltip>
    </>
  );
}

export function ComposerDesignComments({
  design,
  box,
}: {
  design: BesideDesign;
  box: ComposerDraft;
}) {
  const beside = useMemo(
    () => ({ chatId: design.chatId, box }),
    [design.chatId, box],
  );
  return (
    <BesideChatContext value={beside}>
      <Tray key={design.artifactId} design={design} box={box} />
    </BesideChatContext>
  );
}
