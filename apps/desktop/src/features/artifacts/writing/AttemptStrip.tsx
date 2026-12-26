import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactAttempt } from "@/lib/api/artifact-attempts";
import { RunningTime } from "./RunningTime";
import { Spinner } from "@/components/ui/spinner";
import {
  notSavedSentence,
  progressWords,
  unfinishedSentence,
} from "./writing-words";

/** What the strip over an attempt says and offers. */
export function AttemptStrip({
  attempt,
  current,
  hasChat,
  busy,
  onOpenCurrent,
  onStop,
  onSaveAgain,
  onOpenChat,
  onDiscard,
}: {
  attempt: ArtifactAttempt;
  /** The version in use; absent while the attempt would create the Artifact. */
  current: number | null;
  hasChat: boolean;
  busy: boolean;
  onOpenCurrent: () => void;
  onStop: () => void;
  onSaveAgain: () => void;
  onOpenChat: () => void;
  onDiscard: () => void;
}) {
  const { number } = attempt;
  if (attempt.state === "writing") {
    const progress = progressWords(attempt);
    return (
      <div className="attempt-strip">
        <Spinner />
        <span className="attempt-say">
          <b>
            {attempt.agent
              ? `${attempt.agent} is writing v${number}`
              : `v${number} is being written`}
          </b>
          <span>{progress}</span>
        </span>
        <RunningTime className="attempt-time" since={attempt.started_at} />
        <span className="attempt-end">
          {current !== null && (
            <Button variant="ghost" size="compact" onClick={onOpenCurrent}>
              Open current v{current}
            </Button>
          )}
          <Button variant="outline" size="compact" busy={busy} onClick={onStop}>
            <DesktopIcon name="Square" size={14} />
            Stop
          </Button>
        </span>
        <span className="sr-only" role="status">
          {progress}
        </span>
      </div>
    );
  }
  if (attempt.reason === "save_failed")
    return (
      <div className="attempt-strip is-lost">
        <DesktopIcon name="TriangleAlert" />
        <span className="attempt-say" role="status">
          <b>v{number} wasn’t saved</b>
          <span>{notSavedSentence(attempt, current)}</span>
        </span>
        <span className="attempt-end">
          <Button size="compact" busy={busy} onClick={onSaveAgain}>
            Save again
          </Button>
          {hasChat && (
            <Button variant="outline" size="compact" onClick={onOpenChat}>
              Open Chat
            </Button>
          )}
          <Button variant="ghost" size="compact" onClick={onDiscard}>
            Discard v{number}
          </Button>
        </span>
      </div>
    );
  return (
    <div className="attempt-strip is-unfinished">
      <DesktopIcon name="CircleDashed" />
      <span className="attempt-say" role="status">
        <b>v{number} wasn’t finished</b>
        <span> · {unfinishedSentence(attempt)}</span>
      </span>
      {current !== null && (
        <span className="attempt-end">
          <Button variant="link" size="inline" onClick={onOpenCurrent}>
            Open current v{current}
          </Button>
        </span>
      )}
    </div>
  );
}
