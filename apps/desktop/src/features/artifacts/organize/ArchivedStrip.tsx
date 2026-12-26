import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureAlert } from "@/components/ui/failure-alert";
import { artifacts, type ArtifactView } from "@/lib/api/artifacts";
import { useArtifactWrite } from "../use-artifact-write";
import "./organize.css";

/** Above an archived Artifact: that it is archived, and the way back. */
export function ArchivedStrip({
  view,
  onRestored,
}: {
  view: ArtifactView;
  onRestored: () => void;
}) {
  const { write, failure, retry } = useArtifactWrite();
  const done = (saved: boolean) => saved && onRestored();
  return (
    <>
      <div className="artifact-archived">
        <DesktopIcon name="Archive" />
        Archived
        <span className="artifact-archived-end" />
        <Button
          variant="outline"
          size="compact"
          onClick={() =>
            void write(() => artifacts.setArchived(view.id, false)).then(done)
          }
        >
          Restore
        </Button>
      </div>
      {failure && (
        <FailureAlert
          size="compact"
          failure={failure}
          onRetry={() => void retry().then(done)}
        />
      )}
    </>
  );
}
