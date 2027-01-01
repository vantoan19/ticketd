import { useState } from "react";
import { ArtifactFilePreview } from "../ArtifactFilePreview";
import { lastDesignPlace } from "../last-place";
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
  // One page, or a ZIP which may hold one, can open as a screen without a list.
  const pages = view.files.filter((file) => /\.html?$/i.test(file.name));
  const onePage = pages.length === 1 || /\.zip$/i.test(primary?.filename ?? "");
  // A link to a screen, or to all screens, comes before the last place.
  const [resume] = useState(() =>
    entry ? undefined : lastDesignPlace(view.id),
  );
  return (
    <DesignViewer
      artifactId={view.id}
      name={view.title}
      versionId={view.version_id}
      old={view.version_id !== view.current_version_id}
      resume={resume}
      solo={onePage ? view.title : undefined}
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
