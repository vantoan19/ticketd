import type { ComponentType } from "react";
import type { ArtifactType, ArtifactView } from "@/lib/api/artifacts";

export interface ArtifactViewerProps {
  view: ArtifactView;
}

/** The viewer of each type. A type without one shows its primary File's preview. */
export const artifactViewers: Partial<
  Record<ArtifactType, ComponentType<ArtifactViewerProps>>
> = {};
