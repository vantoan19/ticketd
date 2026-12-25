import { SpreadsheetViewer } from "./sheet/SpreadsheetViewer";
import { primaryFile } from "./primary-file";
import type { ArtifactViewerProps } from "./viewers";

export function SpreadsheetArtifact({
  view,
  entry,
  onPlace,
}: ArtifactViewerProps) {
  const file = primaryFile(view);
  return (
    file && (
      <SpreadsheetViewer
        artifactId={view.id}
        versionId={view.version_id}
        file={file}
        entry={entry}
        onPlace={onPlace}
      />
    )
  );
}
