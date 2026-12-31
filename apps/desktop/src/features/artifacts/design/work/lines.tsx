/** The line above the field: who works, waits for an answer or stopped. */
import { lazy, Suspense, useContext } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { ChatRequestsContext } from "@/features/chats/chat-contexts";
import { RunningTime } from "../../writing/RunningTime";
import { CommentsContext } from "../comments/context";
import { FieldLine } from "../comments/FieldLine";
import { useSend } from "../comments/use-send";
import { useActions, useDismiss } from "./actions";
import { WorkContext, type Work, type WorkJob } from "./context";
import { about, phaseOf, shownJob } from "./phase";
import "./work.css";

/** The Chat's own card, loaded when something asks. */
const RequestCard = lazy(() => import("./RequestCard"));

const clock = (at: number) =>
  new Date(at * 1000).toLocaleTimeString(undefined, {
    hour: "numeric",
    minute: "2-digit",
  });

function Mark({ job }: { job: WorkJob }) {
  return (
    <HarnessMark
      harness={job.chat?.harness.id}
      markId={job.chat?.harness.mark_id}
      name={job.name}
      decorative
    />
  );
}

/** Who else could be asked. */
function ChooseAnother({
  work,
  job,
  onChoose,
}: {
  work: Work;
  job: WorkJob;
  onChoose: (to: string) => void;
}) {
  const send = useSend(work.artifactId, work.versionId);
  const others = send.recipients.filter(
    (each) => each.value !== `chat:${job.chat_id}`,
  );
  if (!job.comments.length || !others.length) return null;
  return (
    <DropdownMenu modal={false}>
      <DropdownMenuTrigger asChild>
        <Button variant="edge" size="compact">
          Choose another
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {others.map((each) => (
          <DropdownMenuItem
            key={each.value}
            onSelect={() => onChoose(each.value)}
          >
            {each.label}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Requests that wait behind what the Chat is doing. */
function Next({
  jobs,
  takeBack,
}: {
  jobs: WorkJob[];
  takeBack: (job: WorkJob) => void;
}) {
  if (!jobs.length) return null;
  return (
    <ul className="design-queue" aria-label="Queued">
      {jobs.map((job) => (
        <li key={job.request_id}>
          <DesktopIcon name="ListPlus" size={14} />
          <p>
            <span>Next</span>{" "}
            {job.words.length > 1
              ? `${job.words.length} comments`
              : job.words[0]}
          </p>
          <IconButton
            label="Take back"
            size="icon-compact"
            onClick={() => takeBack(job)}
          >
            <DesktopIcon name="X" />
          </IconButton>
        </li>
      ))}
    </ul>
  );
}

export function useWorkLine() {
  const work = useContext(WorkContext);
  const comments = useContext(CommentsContext);
  const requests = useContext(ChatRequestsContext);
  const actions = useActions(work);
  const { gone, dismiss } = useDismiss();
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
  const next = <Next jobs={queued} takeBack={(each) => void actions.takeBack(each)} />;
  if (!job) return queued.length ? next : null;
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
  const stop = (
    <Button variant="edge" size="compact" onClick={() => void actions.stop(job)}>
      <DesktopIcon name="Square" size={14} />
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
      return (
        <>
          <FieldLine mark={mark} actions={stop}>
            {name} is changing {about(job, work.titles)}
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
        <FieldLine
          mark={mark}
          actions={
            requests && (
              <Button
                variant="edge"
                size="compact"
                onClick={() =>
                  requests.requestChat({
                    kind: "open",
                    chatId: job.chat_id,
                    retention: "active",
                  })
                }
              >
                Open Chat
              </Button>
            )
          }
        >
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
      const passed = resets != null && resets * 1000 <= Date.now();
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
                onChoose={(to) => void actions.sendAgain(job, to)}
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
          <span className="design-answer">{job.answer}</span>
          <span> No new version was saved.</span>
          {failed}
        </FieldLine>
      );
    default:
      return queued.length ? next : null;
  }
}
