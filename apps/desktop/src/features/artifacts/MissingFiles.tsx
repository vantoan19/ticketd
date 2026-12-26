import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import type { ArtifactView } from "@/lib/api/artifacts";
import { missingIn, type MissingFilesTry } from "./use-missing-files";

/** Says that a version is incomplete, with Retry and how the last try went. */
export function MissingFiles({
  view,
  files: { trying, failure, retry },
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
      {!trying && (
        <Button variant="outline" size="compact" onClick={retry}>
          Retry
        </Button>
      )}
    </div>
  );
}
