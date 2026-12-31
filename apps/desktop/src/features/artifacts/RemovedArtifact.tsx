import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import "./removed-artifact.css";

/** In place of a Design whose File was removed: what happened, and the way back. */
export function RemovedArtifact({
  title,
  onBack,
}: {
  title: string;
  /** Absent where there is no library to go back to, as beside a Chat. */
  onBack?: (() => void) | undefined;
}) {
  return (
    <div className="removed-artifact" role="status">
      <DesktopIcon name="File" size="inherit" />
      <strong>This File was removed</strong>
      <p>{title} can no longer show its screens or pictures.</p>
      {onBack && (
        <Button variant="edge" size="compact" onClick={onBack}>
          Back to Artifacts
        </Button>
      )}
    </div>
  );
}
