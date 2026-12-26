import { useState } from "react";
import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { keepPlace, lastPlace } from "./last-place";
import { primaryFile } from "./primary-file";
import { artifactViewers, type ArtifactViewerProps } from "./viewers";

function PrimaryFile({ view }: Pick<ArtifactViewerProps, "view">) {
  const primary = primaryFile(view);
  return primary ? <ArtifactFilePreview file={primary} /> : null;
}

function OpenedStage(props: ArtifactViewerProps) {
  const { view, entry, onPlace } = props;
  const Viewer = artifactViewers[view.artifact_type] ?? PrimaryFile;
  const [start] = useState(() => entry ?? lastPlace(view.id, view.version_id));
  return (
    <Viewer
      {...props}
      entry={start}
      onPlace={(place) => {
        keepPlace(view.id, view.version_id, place);
        onPlace?.(place);
      }}
    />
  );
}

/** Opens at the place a link names, else where this version was left. */
export function ArtifactStage(props: ArtifactViewerProps) {
  const { view, entry } = props;
  // A link to another place in the same version opens the viewer anew.
  const place = entry ? JSON.stringify(entry) : "";
  return (
    <OpenedStage key={`${view.id}~${view.version_id}${place}`} {...props} />
  );
}
