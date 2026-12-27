import { useState, type ReactNode } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  ArtifactNavigation,
  ArtifactOpener,
} from "@/features/documents/navigation";
import {
  artifactOrganize,
  type ArtifactLinkTarget,
} from "@/lib/api/artifact-organize";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { ArtifactPageNavigation } from "../chat/artifact-open";
import { useSteady } from "@/lib/steady";
import type { ViewerPlace } from "../viewer-place";
import "./organize.css";
import "../artifact-dialog.css";

export interface ArtifactDestination {
  id: string;
  /** The pinned version; null follows current. */
  version: string | null;
  /** The slide or range the link names. */
  entry?: ViewerPlace | undefined;
  /** Saves compete to be current: the version history asks which one to continue. */
  choose?: boolean;
  /** Arrive with the library out of the way. */
  expanded?: boolean;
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

/** Follows every `ticketd://artifact/` link below it. */
export function ArtifactLinks({
  onOpen,
  children,
}: {
  onOpen: (destination: ArtifactDestination) => void;
  children: ReactNode;
}) {
  const [stopped, setStopped] = useState<Stopped | null>(null);
  // Steady, so a page showing links is not drawn again with the window.
  const open = useSteady(onOpen);
  const openArtifact = useSteady((id: string) => onOpen({ id, version: null }));
  const followLink = useSteady((uri: string) => void follow(uri));
  async function follow(uri: string) {
    setStopped(null);
    try {
      const target = await artifactOrganize.resolve(uri);
      const { resolution } = target;
      if (resolution.target.state === "unresolved")
        return onOpen({
          id: resolution.artifact_id,
          version: null,
          choose: true,
        });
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
    <ArtifactNavigation.Provider value={followLink}>
      <ArtifactOpener.Provider value={openArtifact}>
        <ArtifactPageNavigation value={open}>{children}</ArtifactPageNavigation>
      </ArtifactOpener.Provider>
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
