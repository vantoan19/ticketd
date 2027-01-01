import { useContext, useState } from "react";
import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { keepPlace, lastPlace } from "./last-place";
import { MissingFilesNotice } from "./MissingFiles";
import { RemovedArtifact } from "./RemovedArtifact";
import { primaryFile } from "./primary-file";
import { MissingFilesContext, missingIn } from "./use-missing-files";
import { artifactViewers, type ArtifactViewerProps } from "./viewers";

function PrimaryFile({ view }: Pick<ArtifactViewerProps, "view">) {
  const primary = primaryFile(view);
  return primary ? <ArtifactFilePreview file={primary} /> : null;
}

function OpenedStage(props: ArtifactViewerProps) {
  const { view, entry, onPlace } = props;
  const Viewer = artifactViewers[view.artifact_type] ?? PrimaryFile;
  // A Design keeps its own place, for the Artifact and not the version.
  const design = view.artifact_type === "design";
  const [start] = useState(
    () => entry ?? (design ? undefined : lastPlace(view.id, view.version_id)),
  );
  return (
    <Viewer
      {...props}
      entry={start}
      onPlace={(place) => {
        if (!design) keepPlace(view.id, view.version_id, place);
        onPlace?.(place);
      }}
    />
  );
}

/** Opens at the place a link names, else where this version was left. */
export function ArtifactStage(
  props: ArtifactViewerProps & { onBack?: (() => void) | undefined },
) {
  const { view, entry, onBack } = props;
  const files = useContext(MissingFilesContext);
  const design = view.artifact_type === "design";
  // Removed is final, so nothing offers a retry for it.
  const missing = missingIn(view).filter((file) => !(design && file.removed));
  // A Design keeps its canvas while its list of screens is there to say which
  // screens are gone. A version that cleanup released cannot be previewed, and
  // without the list nothing of it is drawn.
  if (
    design &&
    view.files.some((file) => file.removed) &&
    (files?.removed ||
      !view.files.some(
        (file) => file.name === "ticketd-design.json" && !file.removed,
      ))
  )
    return <RemovedArtifact title={view.title} onBack={onBack} />;
  // A Design shows the screens it has; any other type is its primary File.
  const nothing =
    view.artifact_type === "design"
      ? missing.length > 0 && missing.length === view.files.length
      : missing.includes(primaryFile(view)!);
  if (nothing) return <PrimaryFile view={view} />;
  // A link to another place in the same version opens the viewer anew, as do the
  // Files it lacked once they are here.
  const place = entry ? JSON.stringify(entry) : "";
  // A removal also opens it anew: its list then names the screens it lost.
  const lacking = missingIn(view)
    .map((file) => file.name)
    .join("/");
  return (
    <>
      {files && missing.length > 0 && (
        <MissingFilesNotice missing={missing} files={files} />
      )}
      <OpenedStage
        // A Design walks through its versions on one canvas.
        key={`${view.id}~${design ? "" : view.version_id}~${lacking}${place}`}
        {...props}
      />
    </>
  );
}
