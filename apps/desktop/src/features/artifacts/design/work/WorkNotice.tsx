/** A request that failed or lost its Agent: why, and the way on. */
import { useContext } from "react";
import { CanvasNotice, type NoticeAction } from "../canvas/floats";
import { CommentsContext } from "../comments/context";
import { useSend } from "../comments/use-send";
import { useActions, useDismiss } from "./actions";
import { WorkContext, type Work, type WorkJob } from "./context";
import { about, phaseOf, shownJob } from "./phase";

function Failed({ work, job }: { work: Work; job: WorkJob }) {
  const actions = useActions(work);
  const { gone, dismiss } = useDismiss();
  const send = useSend(work.artifactId, work.versionId);
  if (gone(job)) return null;
  const lost = phaseOf(job) === "lost";
  const what = about(job, work.titles);
  const others = send.recipients.filter(
    (each) => each.value !== `chat:${job.chat_id}`,
  );
  const offered: NoticeAction[] = [];
  if (lost)
    offered.push({
      label: "Try again",
      primary: true,
      run: () => void actions.goOn(job),
    });
  else if (job.comments.length)
    offered.push({
      label: "Try again",
      primary: true,
      run: () => void actions.sendAgain(job),
    });
  if (job.comments.length)
    for (const each of others.slice(0, 1))
      offered.push({
        // "The Chat that made it" reads on from "Ask"; an Agent's name stays.
        label: `Ask ${each.label.replace(/^(The|This) /, (word) => word.toLowerCase())}`,
        run: () => void actions.sendAgain(job, each.value),
      });
  const why = lost
    ? `${job.name} lost its connection.`
    : `${job.name} stopped with an error.`;
  return (
    <CanvasNotice
      title={`Couldn’t finish ${what}`}
      sentence={
        actions.failure ??
        `${why} Your comments are still here and the Design is unchanged.`
      }
      actions={offered}
      onClose={() => dismiss(job)}
    />
  );
}

export function WorkNotice() {
  const work = useContext(WorkContext);
  const comments = useContext(CommentsContext);
  if (!work) return null;
  const job = shownJob(work.jobs, comments?.send.chosen?.replace(/^chat:/, ""));
  if (!job) return null;
  const phase = phaseOf(job);
  if (phase !== "failed" && phase !== "lost") return null;
  return <Failed key={job.request_id} work={work} job={job} />;
}
