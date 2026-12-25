import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { primaryFile } from "../primary-file";
import type { ArtifactViewerProps } from "../viewers";
import { DesignViewer } from "./DesignViewer";

/** The Design viewer in the Artifact page's slot, with the ordinary preview behind it. */
export function DesignArtifactViewer({
  view,
  entry,
  expanded,
  onPlace,
}: ArtifactViewerProps) {
  const primary = primaryFile(view);
  return (
    <DesignViewer
      artifactId={view.id}
      versionId={view.version_id}
      outline={expanded}
      screen={entry?.kind === "screen" ? entry.id : undefined}
      flow={entry?.kind === "screen" ? entry.flow : undefined}
      opened={entry?.kind === "screen" ? entry.focus : undefined}
      member={primary?.name}
      onScreen={onPlace && ((id) => onPlace({ kind: "screen", id }))}
      incomplete={view.files.some((file) => file.missing !== null)}
      fallback={primary ? <ArtifactFilePreview file={primary} /> : null}
    />
  );
}
