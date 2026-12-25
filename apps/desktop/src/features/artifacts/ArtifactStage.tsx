import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { artifactViewers, type ArtifactViewerProps } from "./viewers";

function PrimaryFile({ view }: ArtifactViewerProps) {
  const primary = view.files.find((file) => file.primary) ?? view.files[0];
  return primary ? <ArtifactFilePreview file={primary} /> : null;
}

export function ArtifactStage({ view }: ArtifactViewerProps) {
  const Viewer = artifactViewers[view.artifact_type] ?? PrimaryFile;
  return <Viewer key={`${view.id}~${view.version_id}`} view={view} />;
}
