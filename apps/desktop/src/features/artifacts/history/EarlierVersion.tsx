import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import type { ArtifactView } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import type { HistoryDialog } from "./HistoryDialogs";
import "./history.css";

/** Says the viewer shows another version than the current one, and leads back. */
export function EarlierVersion({
  view,
  narrow,
  historyOpen,
  onVersion,
  onDialog,
}: {
  view: ArtifactView;
  /** A narrow page has no room for the panel beside the viewer. */
  narrow: boolean;
  historyOpen: boolean;
  onVersion: (version: string | null) => void;
  onDialog: (dialog: HistoryDialog) => void;
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  if (view.unresolved || view.version_id === view.current_version_id)
    return null;
  const shown = versions.value?.find((each) => each.id === view.version_id);
  const incomplete = view.files.some((file) => file.missing !== null);
  return (
    <div className="version-strip">
      {shown?.draft_base == null
        ? `Earlier version · v${view.number}`
        : `Your draft · based on v${shown.draft_base}`}
      {shown && narrow && !historyOpen && !incomplete && !shown.removed && (
        <IconButton
          label={`Restore v${view.number} as v${view.current_number + 1}…`}
          onClick={() => onDialog({ kind: "restore", version: shown })}
        >
          <DesktopIcon name="RotateCcw" />
        </IconButton>
      )}
      <Button variant="link" size="inline" onClick={() => onVersion(null)}>
        Open current v{view.current_number}
      </Button>
    </div>
  );
}
