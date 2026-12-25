import type { ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactView } from "@/lib/api/artifacts";
import { ArchivedStrip } from "./organize/ArchivedStrip";
import { fileIcon, typeIcons } from "./artifact-words";
import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { ArtifactStage } from "./ArtifactStage";
import type { ViewerPlace } from "./viewer-place";
import { EarlierVersion } from "./history/EarlierVersion";
import type { HistoryDialog } from "./history/HistoryDialogs";
import { VersionButton } from "./history/VersionButton";

export function ArtifactViewer({
  view,
  member,
  entry,
  discussionButton,
  details,
  expanded,
  narrow,
  history,
  onHistory,
  onDialog,
  onBack,
  onVersion,
  onMember,
  onDetails,
  onExpanded,
  onFavorite,
  onRestored,
}: {
  view: ArtifactView;
  /** The File shown instead of the viewer, by name. */
  member: string | null;
  /** The slide or range to open at, from a link. */
  entry?: ViewerPlace | undefined;
  discussionButton: ReactNode;
  details: boolean;
  expanded: boolean;
  narrow: boolean;
  history: boolean;
  onHistory: () => void;
  onDialog: (dialog: HistoryDialog) => void;
  onBack: () => void;
  onVersion: (version: string | null) => void;
  onMember: (name: string | null) => void;
  onDetails: () => void;
  onExpanded: () => void;
  onFavorite: () => void;
  onRestored: () => void;
}) {
  const file = view.files.find((each) => each.name === member && !each.primary);
  return (
    <section className="artifacts-viewer" aria-label={view.title}>
      <PaneHeader
        title={view.title}
        titleLevel={2}
        {...(narrow
          ? {
              leading: (
                <IconButton label="Back to library" onClick={onBack}>
                  <DesktopIcon name="ArrowLeft" />
                </IconButton>
              ),
            }
          : { icon: <DesktopIcon name={typeIcons[view.artifact_type]} /> })}
        actions={
          <>
            <IconButton
              label={view.favorite ? "Remove favorite" : "Add favorite"}
              data-favorite={view.favorite}
              onClick={onFavorite}
            >
              <DesktopIcon name="Star" />
            </IconButton>
            {discussionButton}
            <IconButton
              label="Artifact details"
              aria-pressed={details}
              onClick={onDetails}
            >
              <DesktopIcon name="PanelRight" />
            </IconButton>
            {!narrow && (
              <IconButton
                label={expanded ? "Return to library" : "Expand Artifact"}
                onClick={onExpanded}
              >
                <DesktopIcon name={expanded ? "Minimize2" : "Maximize2"} />
              </IconButton>
            )}
          </>
        }
      >
        <VersionButton view={view} open={history} onToggle={onHistory} />
      </PaneHeader>
      {view.archived && <ArchivedStrip view={view} onRestored={onRestored} />}
      <EarlierVersion
        view={view}
        narrow={narrow}
        historyOpen={history}
        onVersion={onVersion}
        onDialog={onDialog}
      />
      {file ? (
        <div className="artifact-member">
          <div className="artifact-member-bar">
            <DesktopIcon name={fileIcon(file.filename)} />
            <span>
              {file.name} · v{view.number}
            </span>
            <button
              type="button"
              className="artifact-bar-button"
              onClick={() => onMember(null)}
            >
              <DesktopIcon name="ArrowLeft" />
              {view.artifact_type === "design" ? "Design" : "Preview"}
            </button>
          </div>
          <ArtifactFilePreview file={file} />
        </div>
      ) : (
        <div className="artifact-stage">
          <ArtifactStage view={view} expanded={expanded} entry={entry} />
        </div>
      )}
    </section>
  );
}
