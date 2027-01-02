/** What a person can do about a job, each by the way its Chat has for it. */
import { useRef, useState } from "react";
import { designRequests } from "@/lib/api/design-requests";
import { describeFailure } from "@/lib/api/describe-failure";
import { sentHere } from "../comments/on-the-way";
import { addressed } from "../comments/use-send";
import type { Work, WorkJob } from "./context";

export function useActions(work: Work | null) {
  const [failure, setFailure] = useState<string | null>(null);
  // A second press of the same Send keeps its request, so it is not sent twice.
  const request = useRef(new Map<string, string>());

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
     * The same requests, to the same Chat or to another. The app sends what it
     * stored, and takes what still waits in a held queue out of it.
     */
    sendAgain: (
      jobs: Pick<WorkJob, "request_id" | "chat_id">[],
      to: string | null = null,
      continues: string | null = null,
    ) =>
      run("send it again", async () => {
        for (const job of jobs) {
          const target = to ?? `chat:${job.chat_id}`;
          const key = `${job.request_id}:${target}`;
          const id = request.current.get(key) ?? crypto.randomUUID();
          request.current.set(key, id);
          await designRequests.send({
            request_id: id,
            artifact_id: work!.artifactId,
            version_id: work!.versionId,
            discussion_ids: [],
            again: job.request_id!,
            ...addressed(target, continues),
          });
          request.current.delete(key);
          sentHere(work!.artifactId);
        }
      }),
  };
}

/** Which endings the person closed, on this computer: closed stays closed. */
const CLOSED = "ticketd.design-work-closed";
const MOST = 200;

function closed(): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(CLOSED) ?? "[]");
    return Array.isArray(value)
      ? value.filter((each) => typeof each === "string")
      : [];
  } catch {
    return [];
  }
}

const dismissed = new Set(closed());

/** A line or notice about how a request ended goes when the person closes it. */
export function useDismiss() {
  const [, draw] = useState(0);
  const key = (job: WorkJob) => `${job.request_id}:${job.turn_id}:${job.state}`;
  return {
    gone: (job: WorkJob) => dismissed.has(key(job)),
    dismiss: (job: WorkJob) => {
      dismissed.add(key(job));
      try {
        localStorage.setItem(
          CLOSED,
          JSON.stringify([...dismissed].slice(-MOST)),
        );
      } catch {
        // Without storage it comes back next time.
      }
      draw((n) => n + 1);
    },
  };
}
