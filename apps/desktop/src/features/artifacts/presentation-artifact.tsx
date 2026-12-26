import { primaryFile } from "./primary-file";
import { PresentationViewer } from "./slides/PresentationViewer";
import type { ArtifactViewerProps } from "./viewers";

export function PresentationArtifact({
  view,
  entry,
  onPlace,
}: ArtifactViewerProps) {
  const file = primaryFile(view);
  return (
    file && (
      <PresentationViewer
        artifactId={view.id}
        versionId={view.version_id}
        file={file}
        entry={entry}
        onPlace={onPlace}
      />
    )
  );
}
