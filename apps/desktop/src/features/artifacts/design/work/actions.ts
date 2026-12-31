/** What a person can do about a job, each by the way its Chat has for it. */
import { useRef, useState } from "react";
import { designRequests } from "@/lib/api/design-requests";
import { describeFailure } from "@/lib/api/describe-failure";
import type { Work, WorkJob } from "./context";

export function useActions(work: Work | null) {
  const [failure, setFailure] = useState<string | null>(null);
  // A second press of the same Send keeps its request, so it is not sent twice.
  const request = useRef<{ key: string; id: string } | null>(null);

  const run = async (what: string, action: () => Promise<unknown>) => {
    setFailure(null);
    try {
      await action();
    } catch (reason) {
      setFailure(describeFailure(reason, what).sentence);
    } finally {
      work?.reload();
    }
  };

  return {
    failure,
    stop: (job: WorkJob) =>
      run("stop it", () => work!.client.stop(job.chat_id)),
    takeBack: (job: WorkJob) =>
      run("take it back", () =>
        work!.client.removeQueued(job.chat_id, job.message_id!),
      ),
    goOn: (job: WorkJob) =>
      run("continue", () =>
        work!.client.continueInterrupted!(job.chat_id, job.turn_id!),
      ),
    later: (job: WorkJob, at: number) =>
      run("continue", () =>
        work!.client.scheduleContinue(
          job.chat_id,
          new Date(at * 1000).toISOString(),
        ),
      ),
    /**
     * The same comments, to the same Chat or to another. Only for a request whose
     * turn is over, so it is certain to have arrived and is not a second copy.
     */
    sendAgain: (job: WorkJob, to = `chat:${job.chat_id}`) =>
      run("send it again", async () => {
        const [kind, id] = [
          to.slice(0, to.indexOf(":")),
          to.slice(to.indexOf(":") + 1),
        ];
        const key = `${job.request_id}:${to}`;
        if (request.current?.key !== key)
          request.current = { key, id: crypto.randomUUID() };
        await designRequests.send({
          request_id: request.current.id,
          artifact_id: work!.artifactId,
          version_id: work!.versionId,
          discussion_ids: job.comments,
          chat_id: kind === "chat" ? id : null,
          agent_id: kind === "agent" ? id : null,
        });
        request.current = null;
      }),
  };
}

const dismissed = new Set<string>();

/** A line or notice about how a request ended goes when the person closes it. */
export function useDismiss() {
  const [, draw] = useState(0);
  const key = (job: WorkJob) => `${job.request_id}:${job.turn_id}:${job.state}`;
  return {
    gone: (job: WorkJob) => dismissed.has(key(job)),
    dismiss: (job: WorkJob) => {
      dismissed.add(key(job));
      draw((n) => n + 1);
    },
  };
}
