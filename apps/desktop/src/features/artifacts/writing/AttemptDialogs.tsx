import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  artifactAttempts,
  type ArtifactAttempt,
  type ArtifactAttemptChoice,
  type ArtifactAttemptSaved,
} from "@/lib/api/artifact-attempts";
import type { ArtifactView } from "@/lib/api/artifacts";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import { useWrote } from "@/lib/workspace-reads";
import "../history/history.css";
import "../artifact-dialog.css";

/** Discard removes what only the attempt holds, so it asks first. */
export function DiscardDialog({
  attempt,
  current,
  onDiscarded,
  onClose,
}: {
  attempt: ArtifactAttempt;
  current: number | null;
  onDiscarded: () => void;
  onClose: () => void;
}) {
  const wrote = useWrote();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  async function discard() {
    setBusy(true);
    setFailure(null);
    try {
      await artifactAttempts.discard(attempt.id);
      await wrote();
      onDiscarded();
    } catch (reason) {
      setFailure(describeFailure(reason, `discard v${attempt.number}`));
      setBusy(false);
    }
  }
  const removed =
    attempt.artifact_type === "design" && attempt.done
      ? `the ${plural(attempt.done, "finished screen")} that ${attempt.done === 1 ? "was" : "were"} not saved`
      : "what was written and not saved";
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title={`Discard v${attempt.number}?`}
      primaryLabel={`Discard v${attempt.number}`}
      primaryVariant="destructive"
      blockedReason={null}
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => void discard()}
    >
      <p className="version-say artifact-modal">
        This removes {removed}.
        {current !== null && ` v${current} stays as it is.`}
      </p>
    </DialogShell>
  );
}

/** Current moved on since the save failed: the person chooses where it goes. */
export function NewerDialog({
  attempt,
  view,
  onSaved,
  onMoved,
  onClose,
}: {
  attempt: ArtifactAttempt;
  /** The Artifact at its current version. */
  view: ArtifactView;
  onSaved: (saved: ArtifactAttemptSaved) => void;
  /** Current moved again: show what is current now. */
  onMoved: () => Promise<void>;
  onClose: () => void;
}) {
  const wrote = useWrote();
  const request = useRef(crypto.randomUUID());
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  async function save(choice: ArtifactAttemptChoice) {
    setBusy(true);
    setFailure(null);
    try {
      const saved = await artifactAttempts.finish(
        request.current,
        attempt.id,
        choice,
      );
      await wrote();
      if (saved.status !== "conflict") return onSaved(saved);
      request.current = crypto.randomUUID();
      await onMoved();
      setBusy(false);
    } catch (reason) {
      setFailure(describeFailure(reason, `save v${attempt.number}`));
      setBusy(false);
    }
  }
  return (
    <DialogShell
      open
      onOpenChange={(open) => !open && onClose()}
      variant="centered"
      size="sm"
      title="A newer version is available"
      cancelLabel="Later"
      primaryLabel={null}
      blockedReason={null}
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={onClose}
    >
      <div className="version-newer artifact-modal">
        <p>
          v{view.current_number} was saved while v{attempt.number} waited. What
          was written is still here.
        </p>
        <Button
          type="button"
          variant="edge"
          size="sm"
          busy={busy}
          onClick={() =>
            void save({
              kind: "alternative",
              title: `${view.title} alternative`,
            })
          }
        >
          <DesktopIcon name="GitBranch" />
          Save as a separate Artifact
        </Button>
        <Button
          type="button"
          variant="edge"
          size="sm"
          busy={busy}
          onClick={() =>
            void save({ kind: "onto", version_id: view.current_version_id })
          }
        >
          <DesktopIcon name="History" />
          Apply to current v{view.current_number}
        </Button>
      </div>
    </DialogShell>
  );
}
