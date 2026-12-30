import { useState, type ReactNode } from "react";
import { lazyView } from "@/app/lazy-view";
import {
  ArtifactNavigation,
  ArtifactOpener,
} from "@/features/documents/navigation";
import { artifactOrganize } from "@/lib/api/artifact-organize";
import { describeFailure } from "@/lib/api/describe-failure";
import { ArtifactPageNavigation } from "../chat/artifact-open";
import { useSteady } from "@/lib/steady";
import type { ViewerPlace } from "../viewer-place";
import type { StoppedArtifactLink } from "./ArtifactLinkStopDialog";

const LazyArtifactLinkStopDialog = lazyView(() =>
  import("./ArtifactLinkStopDialog").then(
    (module) => module.ArtifactLinkStopDialog,
  ),
);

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

/** Follows every `ticketd://artifact/` link below it. */
export function ArtifactLinks({
  onOpen,
  children,
}: {
  onOpen: (destination: ArtifactDestination) => void;
  children: ReactNode;
}) {
  const [stopped, setStopped] = useState<StoppedArtifactLink | null>(null);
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
        <LazyArtifactLinkStopDialog
          stopped={stopped}
          onOpen={onOpen}
          onRetry={(uri) => void follow(uri)}
          onClose={() => setStopped(null)}
        />
      )}
    </ArtifactNavigation.Provider>
  );
}
