/** A Design left on an older version opens on it again. */
import { useEffect, useState } from "react";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "./artifact-reads";
import { lastDesignPlace } from "./last-place";

export function useResumeVersion(
  /** The Artifact opening with no version named; absent otherwise. */
  id: string | undefined,
  view: ArtifactView | undefined,
  onVersion: (version: string) => void,
) {
  // Read as it opens: the canvas writes the place of what it shows.
  const [opened, setOpened] = useState<{ id?: string; version?: string }>({});
  if (opened.id !== id) {
    const left = id === undefined ? undefined : lastDesignPlace(id);
    setOpened({
      ...(id !== undefined && { id }),
      // The newest one then gives way to the newest one now.
      ...(left && !left.latest && { version: left.version }),
    });
  }
  const wanted = opened.id === id ? opened.version : undefined;
  const versions = useRead(artifactVersionsRead, wanted ? id! : skip).value;
  useEffect(() => {
    if (!wanted || !versions || view?.id !== id) return;
    setOpened(({ id }) => (id === undefined ? {} : { id }));
    // A version that is gone leaves the newest one, quietly.
    if (
      wanted !== view?.current_version_id &&
      versions.some((each) => each.id === wanted)
    )
      onVersion(wanted);
  }, [wanted, versions, view, id, onVersion]);
}
