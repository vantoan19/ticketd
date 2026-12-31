/** The mark of the Agent at work, beside the name of each screen it is on. */
import { useContext } from "react";
import { HarnessMark } from "@/features/chats/HarnessMark";
import { WorkContext } from "./context";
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
          <HarnessMark
            harness={job.chat?.harness.id}
            markId={job.chat?.harness.mark_id}
            name={job.name}
            decorative
          />
        </span>
      ))}
    </>
  );
}
