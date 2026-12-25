import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { PaneHeader } from "@/components/ui/list-header";
import type { ArtifactView } from "@/lib/api/artifacts";
import { ArchivedStrip } from "./organize/ArchivedStrip";
import { compactAgo } from "@/lib/format";
import { useNow } from "@/lib/use-now";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactVersionsRead } from "./artifact-reads";
import { fileIcon, typeIcons } from "./artifact-words";
import { ArtifactFilePreview } from "./ArtifactFilePreview";
import { ArtifactStage } from "./ArtifactStage";
import type { ViewerPlace } from "./viewer-place";

function VersionPicker({
  view,
  open,
  onOpenChange,
  onVersion,
}: {
  view: ArtifactView;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onVersion: (version: string | null) => void;
}) {
  const now = useNow();
  const versions = useRead(artifactVersionsRead, open ? view.id : skip);
  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="artifact-bar-button is-version"
          aria-label={`Version ${view.number}`}
        >
          v{view.number}
          <DesktopIcon name="ChevronDown" size={12} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuRadioGroup
          value={view.version_id}
          onValueChange={(id) =>
            onVersion(id === view.current_version_id ? null : id)
          }
        >
          {versions.value?.map((version) => (
            <DropdownMenuRadioItem key={version.id} value={version.id}>
              v{version.number} · {version.saved_by ?? "You"} ·{" "}
              {compactAgo(version.saved_at, now)}
              {version.current && " · Current"}
              {version.approved && " · Approved"}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function ArtifactViewer({
  view,
  member,
  entry,
  details,
  expanded,
  narrow,
  versionsOpen,
  onVersionsOpen,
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
  details: boolean;
  expanded: boolean;
  narrow: boolean;
  versionsOpen: boolean;
  onVersionsOpen: (open: boolean) => void;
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
              label={
                view.favorite ? "Remove from favorites" : "Add to favorites"
              }
              onClick={onFavorite}
            >
              <DesktopIcon name="Star" />
            </IconButton>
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
        <VersionPicker
          view={view}
          open={versionsOpen}
          onOpenChange={onVersionsOpen}
          onVersion={onVersion}
        />
      </PaneHeader>
      {view.archived && <ArchivedStrip view={view} onRestored={onRestored} />}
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
          <ArtifactStage view={view} entry={entry} />
        </div>
      )}
    </section>
  );
}
