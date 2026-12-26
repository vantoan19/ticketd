import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { ArtifactFile, ArtifactView } from "@/lib/api/artifacts";
import { fileIcon } from "./artifact-words";
import { missingIn, type MissingFilesTry } from "./use-missing-files";
import { ViewerNotice } from "./ViewerNotice";
import "./viewer-notice.css";

/** Says that a version is incomplete, with Retry and how the last try went. */
export function MissingFiles({
  view,
  files: { trying, failure, removed, retry },
}: {
  view: ArtifactView;
  files: MissingFilesTry;
}) {
  const missing = missingIn(view);
  if (!missing.length) return null;
  if (failure)
    return <FailureAlert size="compact" failure={failure} onRetry={retry} />;
  return (
    <div className="artifact-repair" role="status">
      <DesktopIcon name="TriangleAlert" />
      {trying ? `Getting ${missing[0]!.filename}…` : "Incomplete version"}
      {!trying && !removed && (
        <Button variant="edge" size="control" onClick={retry}>
          Retry
        </Button>
      )}
    </div>
  );
}

/** In a File's place while it is not on this computer. */
export function UnavailableFile({
  file,
  files,
}: {
  file: ArtifactFile;
  files: MissingFilesTry | null;
}) {
  return (
    <div className="artifact-unavailable" role="status">
      <DesktopIcon name={fileIcon(file.filename)} size={24} />
      <b>
        {files?.trying
          ? `Getting ${file.filename}…`
          : `${file.filename} is unavailable`}
      </b>
      {files?.failure?.sentence}
      {files && file.missing !== null && !files.trying && !files.removed && (
        <Button variant="outline" size="compact" onClick={files.retry}>
          Retry
        </Button>
      )}
    </div>
  );
}

/** Over a version that shows while some of its other Files are not here. */
export function MissingFilesNotice({
  missing,
  files: { trying, failure, removed, retry },
}: {
  missing: ArtifactFile[];
  files: MissingFilesTry;
}) {
  const what =
    missing.length === 1 ? missing[0]!.filename : `${missing.length} Files`;
  return (
    <ViewerNotice
      action={
        !trying &&
        !removed && (
          <Button variant="edge" size="control" onClick={retry}>
            Retry
          </Button>
        )
      }
    >
      {trying
        ? `Getting ${what}…`
        : (failure?.sentence ??
          `${what} ${missing.length === 1 ? "is" : "are"} unavailable`)}
    </ViewerNotice>
  );
}
