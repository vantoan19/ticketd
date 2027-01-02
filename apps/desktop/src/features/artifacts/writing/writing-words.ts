import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import { plural } from "@/lib/format";

/** The fields the words come from, so a list, a strip and a history row share them. */
type Progress = Pick<
  ArtifactAttempt,
  "artifact_type" | "planned" | "done" | "unit"
>;

const count = (value: number) => value.toLocaleString("en-US");

const clock = (seconds: number) =>
  `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

/** How far it is: "8 of 12 screens", "Page 9 of 16", "0:42 of 1:20". */
export function progressWords({
  artifact_type: type,
  planned,
  done,
  unit,
}: Progress): string {
  if (type === "design")
    return planned ? `${count(done)} of ${plural(planned, "screen")}` : "";
  const word = unit?.toLowerCase() ?? "";
  if (/^seconds?$/.test(word))
    return planned ? `${clock(done)} of ${clock(planned)}` : clock(done);
  const counted = /^(page|slide)s?$/.exec(word)?.[1];
  if (counted && planned)
    return `${counted === "page" ? "Page" : "Slide"} ${count(done)} of ${count(planned)}`;
  if (planned)
    return `${count(done)} of ${count(planned)}${unit ? ` ${unit}` : ""}`;
  return done && unit ? `${count(done)} ${unit}` : "";
}

/** The line of a library row while it is written. */
export function writingLine(attempt: Progress): string {
  const progress = progressWords(attempt);
  if (attempt.artifact_type === "design" || !progress)
    return progress ? `Being written · ${progress}` : "Being written";
  return progress;
}

/** How long it has been written: "21s", "3m 40s", "1h 5m". */
export function runningTime(since: string, now: number): string {
  const seconds = Math.max(
    0,
    Math.floor((now - new Date(since).getTime()) / 1000),
  );
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes}m ${seconds % 60}s`;
  return `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

const causes: Record<string, string> = {
  disk_full: "The disk is full.",
  workspace_read_only: "The workspace is read-only.",
  workspace_locked: "Another ticketd operation was using the workspace.",
  workspace_unreadable: "ticketd can’t read the workspace file.",
  too_large: "A file is larger than the upload limit.",
  not_found: "A file to be saved is gone.",
  newer_version: "A newer version was saved first.",
};

/** Why the save failed, by kind. The raw message is never shown in the flow. */
export function failedCause(attempt: Pick<ArtifactAttempt, "error_code">) {
  return (
    causes[attempt.error_code ?? ""] ?? "Something went wrong while saving."
  );
}

const nextSteps: Record<string, string> = {
  disk_full: "Free some space, then save again.",
  workspace_read_only: "Make it writable, then save again.",
};

/** The sentence of the Not saved strip: why, what is safe, and what is in use. */
export function notSavedSentence(
  attempt: Progress & Pick<ArtifactAttempt, "error_code">,
  current: number | null,
): string {
  const next = nextSteps[attempt.error_code ?? ""];
  const safe =
    attempt.artifact_type === "design" && attempt.done
      ? `The ${plural(attempt.done, "finished screen")} ${attempt.done === 1 ? "is" : "are"} safe`
      : "What was written is safe";
  return [
    failedCause(attempt),
    next,
    current === null ? `${safe}.` : `${safe}, and v${current} is still in use.`,
  ]
    .filter(Boolean)
    .join(" ");
}

const stopped: Record<string, string> = {
  stopped: "You stopped it.",
  chat_ended: "The Chat ended.",
  quiet: "Nothing arrived for 10 minutes.",
  restored: "The workspace was restored.",
};

/** How far an unfinished attempt got and why it ended. */
export function unfinishedSentence(
  attempt: Progress & Pick<ArtifactAttempt, "reason" | "error_code">,
): string {
  const progress = progressWords(attempt);
  const why =
    attempt.reason === "save_failed"
      ? failedCause(attempt)
      : (stopped[attempt.reason ?? ""] ?? "");
  return [progress && `${progress}.`, why].filter(Boolean).join(" ");
}
