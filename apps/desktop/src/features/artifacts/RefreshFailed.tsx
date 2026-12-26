import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";

/** A refresh that failed leaves the saved work on screen and says so. */
export function RefreshFailed({ onRetry }: { onRetry: () => void }) {
  return (
    <div className="artifact-refresh" role="status">
      <DesktopIcon name="TriangleAlert" />
      Couldn’t refresh. Showing saved work.
      <Button variant="outline" size="compact" onClick={onRetry}>
        Retry
      </Button>
    </div>
  );
}
