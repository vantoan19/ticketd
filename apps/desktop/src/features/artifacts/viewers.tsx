import type { ComponentType } from "react";
import type { ArtifactType, ArtifactView } from "@/lib/api/artifacts";
import { ArtifactFilePreview } from "./ArtifactFilePreview";

export interface ArtifactViewerProps {
  view: ArtifactView;
}

/** The viewer of each type. A type without one shows its primary File's preview. */
export const artifactViewers: Partial<
  Record<ArtifactType, ComponentType<ArtifactViewerProps>>
> = {};

function PrimaryFile({ view }: ArtifactViewerProps) {
  const primary = view.files.find((file) => file.primary) ?? view.files[0];
  return primary ? <ArtifactFilePreview file={primary} /> : null;
}

export function ArtifactStage({ view }: ArtifactViewerProps) {
  const Viewer = artifactViewers[view.artifact_type] ?? PrimaryFile;
  return <Viewer key={`${view.id}~${view.version_id}`} view={view} />;
}
