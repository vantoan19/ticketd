/** The line above the field: who works, waits for an answer or stopped. */
import { Suspense, useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Square } from "@/lib/icons";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { RunningTime } from "../../writing/RunningTime";
import { PreviewDiscussionContext } from "../../preview-discussion";
import { BesideChatContext } from "../comments/beside";
import { CommentsContext } from "../comments/context";
import { FieldLine } from "../comments/FieldLine";
import { Unchanged } from "../comments/unchanged";
import { useActions, useDismiss } from "./actions";
import { heldBecause } from "./held";
import { WorkContext } from "./context";
import { ChooseAnother, Mark, Next, RequestCard } from "./parts";
import { doing, phaseOf, shownJob } from "./phase";
import "./work.css";

const clock = (at: number) =>
  new Date(at * 1000).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });

export function useWorkLine() {
  const work = useContext(WorkContext);
  const comments = useContext(CommentsContext);
  const requests = useContext(ChatRequestsContext);
  // Stop stands in the field's own row wherever that row is.
  const inChat = !!useContext(BesideChatContext);
  const inField = !!comments?.writable && !inChat;
  const actions = useActions(work);
  const inConversation = !!useContext(PreviewDiscussionContext)?.fieldPlace;
  const { gone, dismiss } = useDismiss();
  // Whether a limit has ended is judged when the line appears.
  const [now] = useState(() => Date.now());
  if (!work) return null;
  const chosen = comments?.send.chosen?.replace(/^chat:/, "");
  const job = shownJob(
    work.jobs.filter((each) => !gone(each)),
    chosen,
  );
  const queued = work.jobs.filter(
    (each) =>
      phaseOf(each) === "waiting" &&
      !!each.message_id &&
      !!each.chat?.queue.some((item) => item.id === each.message_id),
  );
  const next = (
    <Next jobs={queued} takeBack={(each) => void actions.takeBack(each)} />
  );
  const openChat = (chatId: string) =>
    requests && (
      <Button
        variant="edge"
        size="compact"
        onClick={() =>
          requests.requestChat({ kind: "open", chatId, retention: "active" })
        }
      >
        Open Chat
      </Button>
    );
  if (!job) {
    const held = queued.find((each) => heldBecause(each));
    if (!held) return queued.length ? next : null;
    const same = queued.filter((each) => each.chat_id === held.chat_id);
    return (
      <>
        <FieldLine
          mark={<Mark job={held} />}
          wrap
          actions={
            <>
              {openChat(held.chat_id)}
              <ChooseAnother
                work={work}
                job={held}
                moves
                onChoose={(to, continues) =>
                  void actions.askInstead(
                    same,
                    (each) =>
                      !!comments?.send.requests.find(
                        (sent) => sent.request_id === each.request_id,
                      )?.ask,
                    to,
                    continues,
                  )
                }
              />
            </>
          }
        >
          {heldBecause(held)}
          {actions.failure && <span> {actions.failure}</span>}
        </FieldLine>
        {next}
      </>
    );
  }
  const phase = phaseOf(job);
  const name = job.name;
  const close = (
    <IconButton
      label="Dismiss"
      size="icon-compact"
      onClick={() => dismiss(job)}
    >
      <DesktopIcon name="X" />
    </IconButton>
  );
  const mark = <Mark job={job} />;
  const failed = actions.failure && <span> {actions.failure}</span>;
  const stop = inField ? null : (
    <Button
      variant="edge"
      size="compact"
      onClick={() => void actions.stop(job)}
    >
      <Square className="chat-stop-mark" fill="currentColor" />
      Stop
    </Button>
  );
  switch (phase) {
    case "asks":
      return (
        <>
          <Suspense fallback={null}>
            <RequestCard work={work} job={job} stop={stop} />
          </Suspense>
          {next}
        </>
      );
    case "working":
      // The conversation says it over the field, where its answer will stand.
      if (inConversation) return queued.length ? next : null;
      return (
        <>
          <FieldLine mark={mark} actions={stop}>
            {name} {doing(job, work)}
            {job.since && (
              // Read once with the words, not every second.
              <span aria-hidden="true">
                {" "}
                <RunningTime className="design-since" since={job.since} />
              </span>
            )}
            {failed}
          </FieldLine>
          {next}
        </>
      );
    case "unconfirmed":
      return (
        <FieldLine mark={mark} actions={openChat(job.chat_id)}>
          Not certain that {name} got it.
        </FieldLine>
      );
    case "stopped":
      return (
        <FieldLine
          mark={mark}
          actions={
            <>
              <Button
                variant="edge"
                size="compact"
                onClick={() => void actions.goOn(job)}
              >
                Continue
              </Button>
              {close}
            </>
          }
        >
          {name} stopped.{job.handed.length > 0 && " What it made is kept."}
          {failed}
        </FieldLine>
      );
    case "limit": {
      const resets = job.chat?.problem?.resets_at;
      const at = job.chat?.continue_at;
      const passed = resets != null && resets * 1000 <= now;
      return (
        <FieldLine
          mark={mark}
          actions={
            <>
              {!at && resets != null && !passed && (
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => void actions.later(job, resets)}
                >
                  Continue then
                </Button>
              )}
              {passed && !!job.comments.length && (
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => void actions.sendAgain(job)}
                >
                  Try again
                </Button>
              )}
              <ChooseAnother
                work={work}
                job={job}
                onChoose={(to, continues) =>
                  void actions.sendAgain(job, to, continues)
                }
              />
            </>
          }
        >
          {at
            ? `${name} continues at ${clock(Date.parse(at) / 1000)}.`
            : `${name} reached your usage limit.`}
          {!at && resets != null && ` It resets at ${clock(resets)}.`}
          {failed}
        </FieldLine>
      );
    }
    case "unchanged":
      return (
        <FieldLine
          mark={mark}
          wrap
          actions={
            <>
              {!!job.comments.length && (
                <Button
                  variant="ghost"
                  size="compact"
                  onClick={() => void actions.sendAgain(job)}
                >
                  Ask again
                </Button>
              )}
              {close}
            </>
          }
        >
          <Unchanged said={job.answer} />
          {failed}
        </FieldLine>
      );
    default:
      return queued.length ? next : null;
  }
}
