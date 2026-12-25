import { useState, type ReactNode } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { ArchivedStrip } from "./organize/ArchivedStrip";
import { fileIcon, typeIcons } from "./artifact-words";
import { PreviewDiscussionContext } from "./preview-discussion";
import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { ArtifactStage } from "./ArtifactStage";
import { artifactVersionsRead } from "./artifact-reads";
import { ArtifactComparison } from "./compare/ArtifactComparison";
import { comparedFile, comparisonStart } from "./compare/compare-model";
import type { ViewerPlace } from "./viewer-place";
import { EarlierVersion } from "./history/EarlierVersion";
import type { HistoryDialog } from "./history/HistoryDialogs";
import { VersionButton } from "./history/VersionButton";

export function ArtifactViewer({
  view,
  member,
  entry,
  discussionButton,
  onCompare,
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
  attempt,
}: {
  view: ArtifactView;
  /** The File shown instead of the viewer, by name. */
  member: string | null;
  /** The slide or range to open at, from a link. */
  entry?: ViewerPlace | undefined;
  discussionButton: ReactNode;
  /** Comparing closes the Discussion: a pin is on one version, not two. */
  onCompare: () => void;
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
  /**
   * An attempt shown in the version's place. `number` is given when the header
   * names the attempt, not current.
   */
  attempt?: { number?: number | undefined; stage: ReactNode } | undefined;
}) {
  const file = view.files.find((each) => each.name === member && !each.primary);
  const versions = useRead(artifactVersionsRead, view.id || skip);
  const shown = comparedFile(view, file);
  const start = comparisonStart(view, shown, versions.value ?? []);
  const [comparing, setComparing] = useState<string>();
  const place = `${view.id}~${shown?.name}`;
  const compared = comparing === place ? start : null;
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
            {start && !attempt && (
              <button
                type="button"
                className="artifact-bar-button artifact-compare-toggle"
                aria-pressed={compared !== null}
                aria-label={compared ? "Close comparison" : "Compare"}
                onClick={() => {
                  if (!compared) onCompare();
                  setComparing(compared ? undefined : place);
                }}
              >
                <DesktopIcon name="Columns2" />
                {!narrow && (compared ? "Close comparison" : "Compare")}
              </button>
            )}
            {compared === null && discussionButton}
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
        <VersionButton
          view={view}
          open={history}
          onToggle={onHistory}
          writing={attempt?.number}
        />
      </PaneHeader>
      <div className="artifact-compare-host">
        {/* The single view stays laid out underneath, so closing returns to the same place. */}
        <div
          className="artifact-compare-under"
          inert={compared !== null}
          data-covered={compared !== null || undefined}
        >
          {view.archived && (
            <ArchivedStrip view={view} onRestored={onRestored} />
          )}
          {!attempt && (
            <EarlierVersion
              view={view}
              narrow={narrow}
              historyOpen={history}
              onVersion={onVersion}
              onDialog={onDialog}
            />
          )}
          {attempt ? (
            attempt.stage
          ) : file ? (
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
        </div>
        {compared && (
          // The two sides neither take pins nor say what they can hold.
          <PreviewDiscussionContext.Provider value={null}>
            <ArtifactComparison
              key={view.version_id}
              view={view}
              start={compared}
              versions={versions.value ?? []}
            />
          </PreviewDiscussionContext.Provider>
        )}
      </div>
    </section>
  );
}
