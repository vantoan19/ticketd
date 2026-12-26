import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import type { ArtifactView } from "@/lib/api/artifacts";
import { useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "../artifact-reads";
import type { HistoryDialog } from "./HistoryDialogs";
import "./history.css";

/** Says that current waits for a choice, or that the viewer shows another version. */
export function EarlierVersion({
  view,
  narrow,
  historyOpen,
  onVersion,
  onDialog,
  onChoose,
}: {
  view: ArtifactView;
  /** A narrow page has no room for the panel beside the viewer. */
  narrow: boolean;
  historyOpen: boolean;
  onVersion: (version: string | null) => void;
  onDialog: (dialog: HistoryDialog) => void;
  /** Leads to the choice where the header does not. */
  onChoose?: (() => void) | undefined;
}) {
  const versions = useRead(artifactVersionsRead, view.id);
  if (view.unresolved) {
    if (!onChoose || !versions.value) return null;
    const waiting = versions.value.filter((each) => each.contender).length;
    const base = versions.value.find((each) => each.shared_base);
    return (
      <div className="version-strip">
        {`${waiting} handoffs started from v${base?.number}`}
        <Button variant="link" size="inline" onClick={onChoose}>
          Choose one
        </Button>
      </div>
    );
  }
  if (view.version_id === view.current_version_id) return null;
  const shown = versions.value?.find((each) => each.id === view.version_id);
  const incomplete = view.files.some((file) => file.missing !== null);
  return (
    <div className="version-strip">
      {shown?.draft_base == null
        ? `Earlier version · v${view.number}`
        : `Your draft · based on v${shown.draft_base}`}
      {shown && narrow && !historyOpen && !incomplete && !shown.removed && (
        <IconButton
          label={`Restore v${view.number} as v${view.next_number}…`}
          size="icon-control"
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
