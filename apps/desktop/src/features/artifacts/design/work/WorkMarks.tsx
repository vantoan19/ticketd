/** The mark of the Agent at work, beside the name of each screen it is on. */
import { useContext } from "react";
import { WorkContext } from "./context";
import { Mark } from "./parts";
import { busy, phaseOf } from "./phase";

export function WorkMarks({ screen }: { screen: string }) {
  const work = useContext(WorkContext);
  const here = work?.jobs.filter(
    (job) => busy(phaseOf(job)) && job.screens.includes(screen),
  );
  if (!here?.length) return null;
  return (
    <>
      {here.map((job) => (
        <span
          key={job.chat_id}
          className="design-agent"
          role="img"
          aria-label={`${job.name} is working on this screen`}
        >
          <Mark job={job} />
        </span>
      ))}
    </>
  );
}
