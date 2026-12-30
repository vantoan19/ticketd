import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { ArtifactLinkTarget } from "@/lib/api/artifact-organize";
import type { FailureDescription } from "@/lib/api/describe-failure";
import type { ArtifactDestination } from "./ArtifactLinks";
import "./organize.css";
import "../artifact-dialog.css";

export type StoppedArtifactLink =
  | { kind: "failed"; uri: string; failure: FailureDescription }
  | { kind: "target"; target: ArtifactLinkTarget };

export function ArtifactLinkStopDialog({
  stopped,
  onOpen,
  onRetry,
  onClose,
}: {
  stopped: StoppedArtifactLink;
  onOpen: (destination: ArtifactDestination) => void;
  onRetry: (uri: string) => void;
  onClose: () => void;
}) {
  const shell = {
    open: true,
    variant: "centered",
    size: "sm",
    blockedReason: null as string | null,
    onOpenChange: (open: boolean) => !open && onClose(),
  } as const;
  if (stopped.kind === "failed")
    return (
      <DialogShell
        {...shell}
        title="Open Artifact"
        primaryLabel={null}
        cancelLabel="Close"
        onSubmit={onClose}
      >
        <div className="artifact-modal">
          <FailureAlert
            size="compact"
            failure={stopped.failure}
            onRetry={() => onRetry(stopped.uri)}
          />
        </div>
      </DialogShell>
    );
  const { title, current_version_id, resolution } = stopped.target;
  const { artifact_id: id, target } = resolution;
  const name = title ?? "this Artifact";
  if (target.state === "released")
    return (
      <DialogShell
        {...shell}
        title="Version removed"
        // Nothing newer to open: the dialog only closes.
        {...(current_version_id === target.version_id
          ? { primaryLabel: null, cancelLabel: "Close" }
          : { primaryLabel: "Open current version" })}
        onSubmit={() => {
          if (current_version_id !== target.version_id)
            onOpen({ id, version: null });
          onClose();
        }}
      >
        <p className="artifact-dialog-text artifact-modal">
          The contents of v{target.number} of {name} were removed to free space.
        </p>
      </DialogShell>
    );
  return (
    <DialogShell
      {...shell}
      title="Artifact not found"
      primaryLabel={null}
      cancelLabel="Close"
      onSubmit={onClose}
    >
      <p className="artifact-dialog-text artifact-modal">
        This Workspace does not have the Artifact or the version this link
        names.
      </p>
    </DialogShell>
  );
}
