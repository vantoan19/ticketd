/** Where one job stands, from what the Workspace and its Chat say. */
import type { WorkJob } from "./context";

export type Phase =
  | "asks"
  | "working"
  | "waiting"
  | "unconfirmed"
  | "stopped"
  | "limit"
  | "lost"
  | "failed"
  | "unchanged"
  | "done";

export function phaseOf(job: WorkJob): Phase {
  switch (job.state) {
    case "working":
      return job.pending.length ? "asks" : "working";
    case "waiting":
      return "waiting";
    case "unconfirmed":
      return "unconfirmed";
    case "stopped":
      return job.turn_state === "interrupted" ? "stopped" : "done";
    case "answered":
      return job.unchanged ? "unchanged" : "done";
    case "unanswered":
      if (job.unchanged) return "unchanged";
      if (job.turn_state === "unknown") return "lost";
      if (job.turn_state !== "failed") return "done";
      return job.chat?.problem?.kind === "usage_limit" ? "limit" : "failed";
  }
}

export const busy = (phase: Phase) => phase === "working" || phase === "asks";

/** The screens a job is on, in words. */
export function about(
  job: WorkJob,
  titles: ReadonlyMap<string, string>,
): string {
  const named = job.screens.flatMap((id) => titles.get(id) ?? []);
  if (!named.length) return "the Design";
  return named.length === 1 ? named[0]! : `${named.length} screens`;
}

/** What a job does now: a screen this version lacks is drawn, another changed. */
export function doing(
  job: WorkJob,
  {
    titles,
    added,
  }: { titles: ReadonlyMap<string, string>; added: ReadonlySet<string> },
): string {
  const named = job.screens.filter((id) => titles.has(id));
  const drawn = named.length > 0 && named.every((id) => added.has(id));
  return `is ${drawn ? "drawing" : "changing"} ${about(job, titles)}`;
}

/** The job the line speaks about: the chosen Chat's first, then what needs a person. */
export function shownJob(
  jobs: WorkJob[],
  chosen: string | undefined,
): WorkJob | undefined {
  const rank = (job: WorkJob) => {
    const phase = phaseOf(job);
    if (phase === "asks") return 0;
    if (phase === "working") return 1;
    if (phase === "unconfirmed") return 2;
    return phase === "waiting" || phase === "done" ? 9 : 3;
  };
  return [...jobs]
    .reverse()
    .filter((job) => rank(job) < 9)
    .sort(
      (a, b) =>
        rank(a) - rank(b) ||
        Number(b.chat_id === chosen) - Number(a.chat_id === chosen),
    )[0];
}
