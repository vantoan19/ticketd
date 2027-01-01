import { useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import type { ArtifactView } from "@/lib/api/artifacts";
import { skip, useRead } from "@/lib/workspace-reads";
import { ArchivedStrip } from "./organize/ArchivedStrip";
import { typeIcons } from "./artifact-words";
import { PreviewDiscussionContext } from "./preview-discussion";
import { ArtifactStage } from "./ArtifactStage";
import { artifactVersionsRead } from "./artifact-reads";
import { ArtifactComparison } from "./compare/ArtifactComparison";
import { MemberFile } from "./MemberFile";
import { comparedFile, comparisonStart } from "./compare/compare-model";
import type { ViewerPlace } from "./viewer-place";
import { CanvasHeaderContext } from "./design/canvas/header";
import { TimeLineContext } from "./design/versions/context";
import type { useTimeLine } from "./design/versions/use-time-line";
import { PicturePaneContext } from "./design/canvas/picture-pane";
import { DesignMenu } from "./design/DesignMenu";
import { useCanvasHeader } from "./design/canvas/use-header";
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
  onOpenDesign,
  attempt,
  timeLine,
}: {
  view: ArtifactView;
  /** A Design's versions, opened from the version in the path. */
  timeLine: ReturnType<typeof useTimeLine>;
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
  /** Opens a Design shown as a picture, at a screen or at all screens. */
  onOpenDesign: (screen: string | null) => void;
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
  const canvas = useCanvasHeader();
  const design = view.artifact_type === "design";
  // A Design alone on the page wears the canvas's header: the path to a screen.
  const full = design && (expanded || narrow);
  // Beside the list a Design is only a picture, which one click opens.
  const picture = design && !full && !attempt;
  const compare = () => {
    if (!compared) onCompare();
    setComparing(compared ? undefined : place);
  };
  const leave = expanded && !narrow ? onExpanded : onBack;
  return (
    <section
      className="artifacts-viewer"
      aria-label={view.title}
      // One step back from all screens is the list.
      onKeyDown={(event) => {
        if (!full || event.key !== "Escape" || event.defaultPrevented) return;
        if (!(event.target as Element).closest(".design-viewer")) return;
        event.preventDefault();
        leave();
      }}
    >
      <PaneHeader
        title={view.title}
        titleLevel={2}
        {...(full &&
          canvas.all && {
            titleControl: (title: string) => (
              <button
                type="button"
                className="design-title truncate"
                onClick={canvas.all}
              >
                {title}
              </button>
            ),
          })}
        {...(full && !narrow
          ? {
              leading: (
                <ReturnCrumb
                  origin="Artifacts"
                  label="Return to library"
                  onReturn={onExpanded}
                />
              ),
            }
          : full
            ? {
                leading: (
                  <ReturnCrumb
                    origin="Artifacts"
                    label="Back to library"
                    onReturn={onBack}
                  />
                ),
              }
            : narrow
              ? {
                  leading: (
                    <IconButton label="Back to library" onClick={onBack}>
                      <DesktopIcon name="ChevronLeft" />
                    </IconButton>
                  ),
                }
              : // Beside the list a Design's header is its name alone.
                picture
                ? {}
                : {
                    icon: <DesktopIcon name={typeIcons[view.artifact_type]} />,
                  })}
        actions={
          <>
            {!full && !picture && (
              <IconButton
                label={view.favorite ? "Remove favorite" : "Add favorite"}
                data-favorite={view.favorite}
                onClick={onFavorite}
              >
                <DesktopIcon name="Star" />
              </IconButton>
            )}
            {design && canvas.actions}
            {picture && (
              <Button
                variant="outline"
                size="compact"
                className="mr-1.5"
                onClick={() => onOpenDesign(null)}
              >
                Open
              </Button>
            )}
            {!full && !picture && start && !attempt && (
              <button
                type="button"
                className="artifact-bar-button artifact-compare-toggle"
                aria-pressed={compared !== null}
                aria-label={compared ? "Close comparison" : "Compare"}
                onClick={compare}
              >
                <DesktopIcon name="Columns2" />
                <span className="artifact-bar-word">
                  {compared ? "Close comparison" : "Compare"}
                </span>
              </button>
            )}
            {compared === null && discussionButton}
            {full || picture ? (
              <DesignMenu
                favorite={view.favorite}
                onDetails={onDetails}
                onFavorite={onFavorite}
                compare={
                  start && !attempt
                    ? { on: compared !== null, run: compare }
                    : undefined
                }
              />
            ) : (
              <>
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
            )}
            {design && canvas.state}
          </>
        }
      >
        <VersionButton
          view={view}
          open={history || timeLine.open}
          onToggle={design && !attempt ? timeLine.toggle : onHistory}
          writing={attempt?.number}
        />
        {design && canvas.path}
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
          {!attempt && !timeLine.line && (
            <EarlierVersion
              view={view}
              narrow={narrow}
              historyOpen={history}
              onVersion={onVersion}
              onDialog={onDialog}
            />
          )}
          <PicturePaneContext.Provider
            value={picture ? { open: onOpenDesign } : null}
          >
            <CanvasHeaderContext.Provider value={design ? canvas.header : null}>
              {attempt ? (
                attempt.stage
              ) : file ? (
                <MemberFile
                  view={view}
                  file={file}
                  onBack={() => onMember(null)}
                />
              ) : (
                <div className="artifact-stage">
                  <TimeLineContext.Provider value={timeLine.control}>
                    <ArtifactStage
                      view={view}
                      expanded={expanded}
                      entry={entry}
                      onBack={onBack}
                    />
                  </TimeLineContext.Provider>
                  {timeLine.line}
                </div>
              )}
            </CanvasHeaderContext.Provider>
          </PicturePaneContext.Provider>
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
