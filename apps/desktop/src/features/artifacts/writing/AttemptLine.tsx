import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import { compactAgo } from "@/lib/format";
import { RunningTime } from "./RunningTime";
import { Spinner } from "@/components/ui/spinner";
import { failedCause, progressWords, writingLine } from "./writing-words";
import "./writing.css";

/** The time at the end of a row that reads as an attempt. */
export function AttemptAge({
  attempt,
  now,
}: {
  attempt: ArtifactAttempt;
  now: number;
}) {
  return attempt.state === "writing" ? (
    <RunningTime className="artifact-entry-age" since={attempt.started_at} />
  ) : (
    <span className="artifact-entry-age">
      {compactAgo(attempt.last_activity_at, now)}
    </span>
  );
}

/** The second line of a row that reads as an attempt. */
export function AttemptLine({
  attempt,
  current,
}: {
  attempt: ArtifactAttempt;
  /** The Artifact's version in use; absent while there is no Artifact. */
  current: number | null;
}) {
  const failed = attempt.reason === "save_failed";
  const progress = progressWords(attempt);
  return (
    <span
      className="artifact-entry-meta attempt-line"
      data-failed={failed || undefined}
    >
      {attempt.state === "writing" ? (
        <Spinner size={12} />
      ) : (
        <DesktopIcon
          name={failed ? "TriangleAlert" : "CircleDashed"}
          size={14}
        />
      )}
      <span className="truncate">
        {attempt.state === "writing"
          ? writingLine(attempt)
          : failed
            ? `${failedCause(attempt)}${current === null ? "" : ` v${current} is still here.`}`
            : progress
              ? `Not finished · ${progress}`
              : "Not finished"}
      </span>
    </span>
  );
}
