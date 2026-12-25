import { useState, type ReactNode } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { ArtifactNavigation } from "@/features/documents/navigation";
import {
  artifactOrganize,
  type ArtifactLinkTarget,
} from "@/lib/api/artifact-organize";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { ViewerPlace } from "../viewer-place";
import "./organize.css";

export interface ArtifactDestination {
  id: string;
  /** The pinned version; null follows current. */
  version: string | null;
  /** The slide or range the link names. */
  entry?: ViewerPlace | undefined;
}

type Stopped =
  | { kind: "failed"; uri: string; failure: FailureDescription }
  | { kind: "target"; target: ArtifactLinkTarget };

function LinkStop({
  stopped,
  onOpen,
  onRetry,
  onClose,
}: {
  stopped: Stopped;
  onOpen: (destination: ArtifactDestination) => void;
  onRetry: (uri: string) => void;
  onClose: () => void;
}) {
  const [chosen, setChosen] = useState<string | null>(null);
  const shell = {
    open: true,
    size: "sm",
    blockedReason: null as string | null,
    onOpenChange: (open: boolean) => !open && onClose(),
  } as const;
  if (stopped.kind === "failed")
    return (
      <DialogShell
        {...shell}
        title="Open Artifact"
        primaryLabel="Close"
        onSubmit={onClose}
      >
        <FailureAlert
          size="compact"
          failure={stopped.failure}
          onRetry={() => onRetry(stopped.uri)}
        />
      </DialogShell>
    );
  const { title, current_version_id, resolution } = stopped.target;
  const { artifact_id: id, target } = resolution;
  const name = title ?? "this Artifact";
  if (target.state === "released")
    return (
      <DialogShell
        {...shell}
        title="Version cleaned up"
        primaryLabel={
          current_version_id === target.version_id
            ? "Close"
            : "Open current version"
        }
        onSubmit={() => {
          if (current_version_id !== target.version_id)
            onOpen({ id, version: null });
          onClose();
        }}
      >
        <p className="artifact-dialog-text">
          The contents of v{target.number} of {name} were cleaned up. The
          version keeps its number.
        </p>
      </DialogShell>
    );
  if (target.state === "unresolved")
    return (
      <DialogShell
        {...shell}
        title="Choose a version"
        primaryLabel="Open version"
        blockedReason={chosen ? null : ""}
        onSubmit={() => {
          onOpen({ id, version: chosen });
          onClose();
        }}
      >
        <fieldset className="artifact-choices">
          <legend className="artifact-dialog-text">
            Saves made apart compete for the current version of {name}.
          </legend>
          {target.candidates.map((candidate, index) => (
            <label key={candidate.version_id}>
              <input
                type="radio"
                name="artifact-candidate"
                checked={chosen === candidate.version_id}
                onChange={() => setChosen(candidate.version_id)}
              />
              v{candidate.number} · save {index + 1}
            </label>
          ))}
        </fieldset>
      </DialogShell>
    );
  return (
    <DialogShell
      {...shell}
      title="Artifact not found"
      primaryLabel="Close"
      onSubmit={onClose}
    >
      <p className="artifact-dialog-text">
        This Workspace does not have the Artifact or the version this link
        names.
      </p>
    </DialogShell>
  );
}

/** Follows every `ticketd://artifact/` link below it. */
export function ArtifactLinks({
  onOpen,
  children,
}: {
  onOpen: (destination: ArtifactDestination) => void;
  children: ReactNode;
}) {
  const [stopped, setStopped] = useState<Stopped | null>(null);
  async function follow(uri: string) {
    setStopped(null);
    try {
      const target = await artifactOrganize.resolve(uri);
      const { resolution } = target;
      if (resolution.target.state !== "version")
        return setStopped({ kind: "target", target });
      onOpen({
        id: resolution.artifact_id,
        version: resolution.pinned_version_id,
        entry: resolution.place ?? undefined,
      });
    } catch (reason) {
      setStopped({
        kind: "failed",
        uri,
        failure: describeFailure(reason, "open this link"),
      });
    }
  }
  return (
    <ArtifactNavigation.Provider value={(uri) => void follow(uri)}>
      {children}
      {stopped && (
        <LinkStop
          stopped={stopped}
          onOpen={onOpen}
          onRetry={(uri) => void follow(uri)}
          onClose={() => setStopped(null)}
        />
      )}
    </ArtifactNavigation.Provider>
  );
}
