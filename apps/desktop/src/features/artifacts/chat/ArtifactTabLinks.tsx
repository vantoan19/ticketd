import { useContext, type ReactNode } from "react";
import { ArtifactNavigation } from "@/features/documents/navigation";
import { artifactOrganize } from "@/lib/api/artifact-organize";
import { useSteady } from "@/lib/steady";
import {
  ArtifactChat,
  ArtifactTabOpener,
  type ArtifactTabRequest,
} from "./artifact-open";

/**
 * Sends Artifacts opened below it to a tab: cards, lists and links. A link that
 * cannot open there, or names a place, is followed as it is elsewhere.
 */
export function ArtifactTabLinks({
  onOpen,
  chatId = null,
  children,
}: {
  /** Absent where there are no tabs. */
  onOpen: ((request: ArtifactTabRequest) => void) | null;
  /** The Chat below, when this is one. */
  chatId?: string | null;
  children: ReactNode;
}) {
  const outer = useContext(ArtifactNavigation);
  async function follow(uri: string) {
    try {
      const target = await artifactOrganize.resolve(uri);
      const { resolution } = target;
      if (resolution.target.state !== "version" || resolution.place)
        return outer?.(uri);
      onOpen!({
        id: resolution.artifact_id,
        version: resolution.pinned_version_id,
        title: target.title ?? "Artifact",
      });
    } catch {
      // The page's follower says why, and offers Retry.
      outer?.(uri);
    }
  }
  const followLink = useSteady((uri: string) => void follow(uri));
  // The same tree with and without tabs, so what is below keeps its state.
  return (
    <ArtifactTabOpener value={onOpen}>
      <ArtifactChat value={chatId}>
        <ArtifactNavigation value={onOpen ? followLink : outer}>
          {children}
        </ArtifactNavigation>
      </ArtifactChat>
    </ArtifactTabOpener>
  );
}
