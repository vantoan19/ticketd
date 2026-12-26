import { DesktopIcon } from "@/components/ui/desktop-icon";
import type { ArtifactFile, ArtifactView } from "@/lib/api/artifacts";
import { fileIcon } from "./artifact-words";
import { ArtifactFilePreview } from "./ArtifactFilePreview";

/** One File of a version in the viewer's place, with the way back. */
export function MemberFile({
  view,
  file,
  onBack,
}: {
  view: ArtifactView;
  file: ArtifactFile;
  onBack: () => void;
}) {
  return (
    <div className="artifact-member">
      <div className="artifact-member-bar">
        <DesktopIcon name={fileIcon(file.filename)} />
        <span>
          {file.name} · v{view.number}
        </span>
        <button type="button" className="artifact-bar-button" onClick={onBack}>
          <DesktopIcon name="ArrowLeft" />
          {view.artifact_type === "design" ? "Design" : "Preview"}
        </button>
      </div>
      <ArtifactFilePreview file={file} />
    </div>
  );
}
