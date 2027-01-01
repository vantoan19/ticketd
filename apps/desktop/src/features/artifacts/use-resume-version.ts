/** A Design left on an older version opens on it again. */
import { useEffect, useRef, useState } from "react";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "./artifact-reads";
import { lastDesignPlace } from "./last-place";

export function useResumeVersion(
  /** The Artifact that is open; absent while none is. */
  id: string | undefined,
  /** It was opened at a version or place of its own. */
  named: boolean,
  view: ArtifactView | undefined,
  onVersion: (version: string) => void,
) {
  // Read only as it opens: after that the canvas writes the place of what it
  // shows, and the version the person chooses stays chosen.
  const [opened, setOpened] = useState<{ id?: string; version?: string }>({});
  if (opened.id !== id) {
    const left = id === undefined || named ? undefined : lastDesignPlace(id);
    setOpened({
      ...(id !== undefined && { id }),
      // The newest one then gives way to the newest one now.
      ...(left && !left.latest && { version: left.version }),
    });
  }
  const wanted = opened.id === id ? opened.version : undefined;
  const versions = useRead(artifactVersionsRead, wanted ? id! : skip).value;
  // Once for each opening, so the person can choose another version after.
  const done = useRef<object>(undefined);
  useEffect(() => {
    if (!wanted || !versions || view?.id !== id || done.current === opened)
      return;
    done.current = opened;
    // A version that is gone leaves the newest one, quietly.
    if (
      wanted !== view?.current_version_id &&
      versions.some((each) => each.id === wanted)
    )
      onVersion(wanted);
  }, [wanted, versions, view, id, onVersion, opened]);
}
