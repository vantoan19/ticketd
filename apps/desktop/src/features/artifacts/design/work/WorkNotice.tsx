/** A request that failed or lost its Agent: why, and the way on. */
import { useContext } from "react";
import { CanvasNotice, type NoticeAction } from "../canvas/floats";
import { CommentsContext } from "../comments/context";
import { useActions, useDismiss } from "./actions";
import { ChooseAnother } from "./parts";
import { WorkContext, type Work, type WorkJob } from "./context";
import { about, phaseOf, shownJob } from "./phase";

function Failed({ work, job }: { work: Work; job: WorkJob }) {
  const actions = useActions(work);
  const { gone, dismiss } = useDismiss();
  if (gone(job)) return null;
  const lost = phaseOf(job) === "lost";
  const what = about(job, work.titles);
  const offered: NoticeAction[] = [];
  if (lost)
    offered.push({
      label: "Try again",
      primary: true,
      run: () => void actions.goOn(job),
    });
  else if (job.again)
    offered.push({
      label: "Try again",
      primary: true,
      run: () => void actions.sendAgain([job]),
    });
  if (job.again)
    offered.push({
      label: "Choose another",
      node: (
        <ChooseAnother
          work={work}
          job={job}
          variant="outline"
          onChoose={(to, continues) =>
            void actions.sendAgain([job], to, continues)
          }
        />
      ),
    });
  const why = lost
    ? `${job.name} lost its connection.`
    : `${job.name} stopped with an error.`;
  const kept = job.handed.length > 0
    ? "Your comments are still here. What it made is kept."
    : "Your comments are still here and the Design is unchanged.";
  return (
    <CanvasNotice
      title={`Couldn’t finish ${what}`}
      sentence={
        actions.failure ?? `${why} ${kept}`
      }
      actions={offered}
      onClose={() => dismiss(job)}
    />
  );
}

export function WorkNotice() {
  const work = useContext(WorkContext);
  const comments = useContext(CommentsContext);
  const { gone } = useDismiss();
  if (!work) return null;
  const job = shownJob(
    work.jobs.filter((each) => !gone(each)),
    comments?.send.chosen?.replace(/^chat:/, ""),
  );
  if (!job) return null;
  const phase = phaseOf(job);
  if (phase !== "failed" && phase !== "lost") return null;
  return <Failed key={job.request_id} work={work} job={job} />;
}
