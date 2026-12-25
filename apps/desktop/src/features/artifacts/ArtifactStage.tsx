import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { primaryFile } from "./primary-file";
import { artifactViewers, type ArtifactViewerProps } from "./viewers";

function PrimaryFile({ view }: Pick<ArtifactViewerProps, "view">) {
  const primary = primaryFile(view);
  return primary ? <ArtifactFilePreview file={primary} /> : null;
}

export function ArtifactStage(props: ArtifactViewerProps) {
  const { view } = props;
  const Viewer = artifactViewers[view.artifact_type] ?? PrimaryFile;
  return <Viewer key={`${view.id}~${view.version_id}`} {...props} />;
}
