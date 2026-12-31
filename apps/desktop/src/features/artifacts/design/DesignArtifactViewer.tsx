import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { RemovedArtifact } from "../RemovedArtifact";
import { primaryFile } from "../primary-file";
import type { ArtifactViewerProps } from "../viewers";
import { DesignViewer } from "./DesignViewer";

/** The Design viewer in the Artifact page's slot, with the ordinary preview behind it. */
export function DesignArtifactViewer({
  view,
  entry,
  onPlace,
  onBack,
}: ArtifactViewerProps & { onBack?: (() => void) | undefined }) {
  const primary = primaryFile(view);
  // A removed File's screens are left out of the list and named there.
  const missing = view.files.filter(
    (file) => file.missing !== null && !file.removed,
  );
  const removed = view.files.some((file) => file.removed);
  return (
    <DesignViewer
      artifactId={view.id}
      versionId={view.version_id}
      old={view.version_id !== view.current_version_id}
      screen={entry?.kind === "screen" ? entry.id : undefined}
      flow={entry?.kind === "screen" ? entry.flow : undefined}
      member={primary?.name}
      onScreen={onPlace && ((id) => onPlace({ kind: "screen", id }))}
      page={entry?.kind === "page" ? entry.id : undefined}
      onPage={onPlace && ((id) => onPlace({ kind: "page", id }))}
      incomplete={missing.length > 0}
      playHint={`Retry the missing ${
        missing[0]?.role === "script" ? "script" : "File"
      } to play.`}
      fallback={
        // With no screen left to show, the whole Design says so.
        removed ? (
          <RemovedArtifact title={view.title} onBack={onBack} />
        ) : primary ? (
          <ArtifactFilePreview file={primary} />
        ) : null
      }
    />
  );
}
